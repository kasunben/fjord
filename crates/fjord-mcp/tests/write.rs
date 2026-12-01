//! `fjord_capture` and `fjord_wiki_write` over MCP, against a fixture vault.

mod common;

use std::{fs, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{PAGE_ID, RAW_ID, Vault, paths};
use fjord_core::{access::Preset, access::Sensitivity, note::WikiNote, sidecar::RawSidecar};
use serde_json::{Value, json};

const PAGE: &str = "wiki/concepts/fjords.md";

fn sidecar(vault: &Vault, path: &str) -> RawSidecar {
    RawSidecar::from_json(&vault.text(&format!("{path}.meta.json"))).unwrap()
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

/// Make every commit fail, as a rejecting hook would.
#[cfg(unix)]
fn break_commits(vault: &Vault) {
    use std::os::unix::fs::PermissionsExt;
    let hook = vault.root().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn capture_stores_text_in_the_mcp_folder_and_commits() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;

    let captured = client
        .ok(
            "fjord_capture",
            json!({ "text": "A walrus note", "tags": ["arctic"], "sensitivity": "internal" }),
        )
        .await;
    let path = str_of(&captured, "path");
    assert!(
        path.starts_with("stdin/mcp/") && path.ends_with(".md"),
        "{path}"
    );
    assert_eq!(vault.text(path), "A walrus note");
    let meta = sidecar(&vault, path);
    assert_eq!(meta.id, str_of(&captured, "id"));
    assert_eq!(meta.client, "mcp");
    assert_eq!(meta.device_id, "k7f3ab");
    assert_eq!(meta.sensitivity, Some(Sensitivity::Internal));
    assert_eq!(meta.tags, ["arctic"]);
    assert_eq!(vault.subjects()[0], "fjord: capture 1 item");
    assert!(vault.uncommitted().is_empty(), "{:?}", vault.uncommitted());

    // Found and readable straight away.
    let page = client
        .ok("fjord_search", json!({ "query": "walrus" }))
        .await;
    assert_eq!(paths(&page), [path]);
    let note = client
        .ok("fjord_read", json!({ "id": captured["id"] }))
        .await;
    assert_eq!(note["content"], "A walrus note");

    // The same text again is a second file, never an overwrite.
    let again = client
        .ok("fjord_capture", json!({ "text": "A walrus note" }))
        .await;
    assert_ne!(again["path"], captured["path"]);
    assert_eq!(
        sidecar(&vault, str_of(&again, "path")).sensitivity,
        Some(Sensitivity::Private),
        "the vault's capture default"
    );
}

#[tokio::test]
async fn capture_stores_files_sent_as_base64() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let bytes = [0x25, 0x50, 0x44, 0x46, 0x00, 0xFF];

    let captured = client
        .ok(
            "fjord_capture",
            json!({ "content_base64": STANDARD.encode(bytes), "file_name": "Scan 12.PDF" }),
        )
        .await;
    let path = str_of(&captured, "path");
    assert!(path.ends_with("-scan-12.pdf"), "{path}");
    assert_eq!(fs::read(vault.root().join(path)).unwrap(), bytes);
    assert_eq!(
        sidecar(&vault, path).original_name.as_deref(),
        Some("Scan 12.PDF")
    );

    let unnamed = client
        .ok(
            "fjord_capture",
            json!({ "content_base64": STANDARD.encode(bytes) }),
        )
        .await;
    assert!(str_of(&unnamed, "path").ends_with(".bin"));
    assert!(vault.uncommitted().is_empty());
}

#[tokio::test]
async fn capture_refuses_bad_input_without_writing() {
    let vault = Vault::new();
    vault.write("fjord.json", &{
        let mut manifest: Value = serde_json::from_str(&vault.text("fjord.json")).unwrap();
        manifest["raw"] = json!({ "max_file_mb": 1 });
        manifest.to_string()
    });
    let client = vault.client(Preset::Owner).await;
    let before = (vault.subjects(), vault.uncommitted());

    for args in [
        json!({}),
        json!({ "text": "" }),
        json!({ "text": "a", "content_base64": "YQ==" }),
        json!({ "content_base64": "not base64!" }),
        json!({ "text": "a", "file_name": "../escape.md" }),
        json!({ "text": "a", "file_name": "a/b.md" }),
        json!({ "text": "a", "file_name": ".DS_Store" }),
        json!({ "text": "a", "tags": ["two words"] }),
        json!({ "text": "a", "sensitivity": "topsecret" }),
        // The folder and any server-side file are not the caller's to choose.
        json!({ "text": "a", "client": "cli" }),
        json!({ "path": "/etc/hosts" }),
    ] {
        assert_eq!(
            client.code("fjord_capture", args.clone()).await,
            "invalid_argument",
            "{args}"
        );
    }
    let big = "x".repeat(1024 * 1024 + 1);
    for args in [
        json!({ "text": big }),
        json!({ "content_base64": STANDARD.encode(&big) }),
    ] {
        assert_eq!(client.code("fjord_capture", args).await, "too_large");
    }
    assert_eq!((vault.subjects(), vault.uncommitted()), before);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_capture_leaves_nothing_behind() {
    let vault = Vault::new();
    break_commits(&vault);
    let client = vault.client(Preset::Owner).await;
    assert_eq!(
        client
            .code("fjord_capture", json!({ "text": "lost" }))
            .await,
        "internal"
    );
    assert!(vault.uncommitted().is_empty(), "{:?}", vault.uncommitted());
}

#[tokio::test]
async fn capture_follows_the_preset_matrix() {
    let vault = Vault::new();
    for preset in [Preset::Capture, Preset::Assistant] {
        let client = vault.client(preset).await;
        let captured = client.ok("fjord_capture", json!({ "text": "note" })).await;
        assert!(str_of(&captured, "path").starts_with("stdin/mcp/"));
    }
    for preset in [Preset::Curator, Preset::Reader] {
        let client = vault.client(preset).await;
        assert_eq!(
            client
                .code("fjord_capture", json!({ "text": "note" }))
                .await,
            "not_found",
            "{preset:?}"
        );
    }
}

#[tokio::test]
async fn wiki_write_creates_a_page_and_commits_it() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let path = "wiki/entities/bergen/city.md";

    let written = client
        .ok(
            "fjord_wiki_write",
            json!({
                "path": path,
                "content": "---\ntitle: Bergen\ntags: [city]\naliases: [BGO]\n---\n# Bergen\nRainy puffins.\n"
            }),
        )
        .await;
    assert_eq!(written["created"], true);
    let note = WikiNote::parse(&vault.text(path)).unwrap();
    let fm = note.frontmatter;
    assert_eq!(fm.id.as_deref(), Some(str_of(&written, "id")));
    assert_eq!(fm.title.as_deref(), Some("Bergen"));
    assert_eq!(fm.tags, ["city"]);
    assert_eq!(fm.extra, ["aliases: [BGO]"]);
    assert!(fm.created.is_some() && fm.created == fm.updated);
    assert_eq!(note.body, "# Bergen\nRainy puffins.\n");
    assert_eq!(vault.subjects()[0], "fjord: create wiki page");
    assert!(vault.uncommitted().is_empty(), "{:?}", vault.uncommitted());

    let read = client.ok("fjord_read", json!({ "path": path })).await;
    assert_eq!(read["hash"], written["hash"]);
    let page = client
        .ok("fjord_search", json!({ "query": "puffins" }))
        .await;
    assert_eq!(paths(&page), [path]);
}

#[tokio::test]
async fn wiki_write_updates_only_the_version_that_was_read() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    let update =
        |base: &Value, body: &str| json!({ "path": PAGE, "content": body, "base_hash": base });

    // Without a hash, an existing page is never replaced.
    assert_eq!(
        client
            .code("fjord_wiki_write", json!({ "path": PAGE, "content": "x" }))
            .await,
        "conflict"
    );

    let first = client
        .ok(
            "fjord_wiki_write",
            update(&read["hash"], "# Fjords\nUpdated.\n"),
        )
        .await;
    assert_eq!(first["created"], false);
    assert_eq!(first["id"], PAGE_ID);
    // A body without frontmatter keeps the page's own.
    let note = WikiNote::parse(&vault.text(PAGE)).unwrap();
    assert_eq!(note.frontmatter.title.as_deref(), Some("Fjords of Norway"));
    assert_eq!(note.frontmatter.tags, ["geography"]);
    assert_eq!(note.body, "# Fjords\nUpdated.\n");
    assert_eq!(vault.subjects()[0], "fjord: update wiki page");

    // The hash just used is now stale.
    let before = vault.text(PAGE);
    assert_eq!(
        client
            .code("fjord_wiki_write", update(&read["hash"], "stale"))
            .await,
        "conflict"
    );
    assert_eq!(vault.text(PAGE), before);

    // The returned hash is good for the next write.
    client
        .ok("fjord_wiki_write", update(&first["hash"], "# Again\n"))
        .await;

    // A page deleted since it was read is a conflict too.
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    fs::remove_file(vault.root().join(PAGE)).unwrap();
    assert_eq!(
        client
            .code("fjord_wiki_write", update(&read["hash"], "back"))
            .await,
        "conflict"
    );
    assert!(!vault.root().join(PAGE).exists());
}

#[tokio::test]
async fn wiki_write_rejects_a_hand_edit_and_never_loses_it() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;

    // A person edits the page without committing.
    let edited = format!("{}My own line.\n", vault.text(PAGE));
    vault.write(PAGE, &edited);
    vault.write("wiki/unrelated.md", "staged by hand");
    vault
        .git
        .add(["wiki/unrelated.md"], fjord_git::DEFAULT_WAIT)
        .unwrap();
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": PAGE, "content": "x", "base_hash": read["hash"] })
            )
            .await,
        "conflict"
    );
    assert_eq!(vault.text(PAGE), edited);

    // After reading the edit, replacing the page keeps it in history.
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    client
        .ok(
            "fjord_wiki_write",
            json!({ "path": PAGE, "content": "# New\n", "base_hash": read["hash"] }),
        )
        .await;
    assert_eq!(
        vault.subjects()[..2],
        [
            "fjord: update wiki page",
            "fjord: save wiki page before update"
        ]
    );
    let kept = vault.git.run("show", [format!("HEAD~1:{PAGE}")]).unwrap();
    assert_eq!(kept, edited);
    assert_eq!(vault.uncommitted(), ["wiki/unrelated.md"], "left staged");
}

#[tokio::test]
async fn wiki_write_keeps_the_id_creation_time_and_sensitivity() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let path = "wiki/health.md";
    let first = client
        .ok(
            "fjord_wiki_write",
            json!({
                "path": path,
                "content": "---\nsensitivity: secret\ncreated: 2020-01-01T00:00:00Z\n---\nv1\n"
            }),
        )
        .await;
    let second = client
        .ok(
            "fjord_wiki_write",
            json!({
                "path": path,
                "content": "---\ntitle: Health\n---\nv2\n",
                "base_hash": first["hash"]
            }),
        )
        .await;
    let fm = WikiNote::parse(&vault.text(path)).unwrap().frontmatter;
    assert_eq!(fm.id.as_deref(), Some(str_of(&first, "id")));
    assert_eq!(fm.sensitivity, Some(Sensitivity::Secret), "not dropped");
    assert_eq!(fm.created.unwrap().as_str(), "2020-01-01T00:00:00Z");

    // Changing the level is possible when it is said out loud.
    client
        .ok(
            "fjord_wiki_write",
            json!({
                "path": path,
                "content": "---\nsensitivity: internal\n---\nv3\n",
                "base_hash": second["hash"]
            }),
        )
        .await;
    let fm = WikiNote::parse(&vault.text(path)).unwrap().frontmatter;
    assert_eq!(fm.sensitivity, Some(Sensitivity::Internal));

    let read = client.ok("fjord_read", json!({ "path": path })).await;
    let other_id = format!("---\nid: {PAGE_ID}\n---\nv4\n");
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": path, "content": other_id, "base_hash": read["hash"] })
            )
            .await,
        "invalid_argument"
    );
}

#[tokio::test]
async fn wiki_write_stays_inside_the_wiki() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let rules = vault.text(".fjordignore");
    vault.write(".fjordignore", &format!("{rules}\nwiki/private/\n"));
    let ignore = vault.text(".gitignore");
    vault.write(".gitignore", &format!("{ignore}\nwiki/scratch/\n"));
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("target.md"), "outside").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.path(), vault.root().join("wiki/linked")).unwrap();
        symlink(
            outside.path().join("target.md"),
            vault.root().join("wiki/link.md"),
        )
        .unwrap();
    }
    let before = (vault.subjects(), vault.uncommitted());

    for path in [
        "stdin/cli/new.md",
        "out/new.md",
        "fjord.json",
        "new.md",
        "wiki",
        "wiki/page.txt",
        "wiki/../stdin/new.md",
        "/tmp/new.md",
        "wiki//new.md",
        "wiki\\new.md",
        "wiki/back\\slash.md",
        "Wiki/new.md",
        "wiki/.hidden.md",
        "wiki/.obsidian/new.md",
        "wiki/private/new.md",
        "wiki/scratch/new.md",
        "wiki/linked/new.md",
        "wiki/link.md",
        "wiki/Concepts/new.md",
        "wiki/concepts/Fjords.md",
        "wiki/concepts/fjords.md/new.md",
    ] {
        assert_eq!(
            client
                .code("fjord_wiki_write", json!({ "path": path, "content": "x" }))
                .await,
            "invalid_argument",
            "{path}"
        );
    }
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": "wiki/bad.md", "content": "---\nsensitivity: high\n---\n" })
            )
            .await,
        "invalid_argument"
    );
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": "wiki/big.md", "content": "x".repeat(1024 * 1024 + 1) })
            )
            .await,
        "too_large"
    );
    assert_eq!((vault.subjects(), vault.uncommitted()), before);
    assert_eq!(
        fs::read_to_string(outside.path().join("target.md")).unwrap(),
        "outside"
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn wiki_write_takes_pattern_characters_literally() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    vault.write("wiki/a.md", "left alone");
    client
        .ok(
            "fjord_wiki_write",
            json!({ "path": "wiki/[a].md", "content": "brackets" }),
        )
        .await;
    assert_eq!(vault.uncommitted(), ["wiki/a.md"]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_wiki_write_restores_the_page() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    let before = vault.text(PAGE);
    break_commits(&vault);

    for args in [
        json!({ "path": PAGE, "content": "x", "base_hash": read["hash"] }),
        json!({ "path": "wiki/fresh/deep/page.md", "content": "x" }),
    ] {
        assert_eq!(client.code("fjord_wiki_write", args).await, "internal");
    }
    assert_eq!(vault.text(PAGE), before);
    assert!(!vault.root().join("wiki/fresh").exists());
    assert!(vault.uncommitted().is_empty(), "{:?}", vault.uncommitted());
}

#[tokio::test]
async fn only_the_owner_writes_the_wiki_for_now() {
    let vault = Vault::new();
    for preset in [
        Preset::Curator,
        Preset::Capture,
        Preset::Assistant,
        Preset::Reader,
    ] {
        let client = vault.client(preset).await;
        assert_eq!(
            client
                .code(
                    "fjord_wiki_write",
                    json!({ "path": "wiki/x.md", "content": "x" })
                )
                .await,
            "not_found",
            "{preset:?}"
        );
    }
    assert!(!vault.root().join("wiki/x.md").exists());
}

#[tokio::test]
async fn writers_wait_for_the_vault_lock() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let held = fjord_git::VaultLock::acquire(vault.root(), Duration::ZERO).unwrap();
    for (tool, args) in [
        ("fjord_capture", json!({ "text": "x" })),
        (
            "fjord_wiki_write",
            json!({ "path": "wiki/x.md", "content": "x" }),
        ),
    ] {
        assert_eq!(client.code(tool, args).await, "conflict", "{tool}");
    }
    drop(held);
    assert!(vault.uncommitted().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn capture_never_writes_through_a_symlink() {
    let vault = Vault::new();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), vault.root().join("stdin/mcp")).unwrap();
    let client = vault.client(Preset::Owner).await;
    let (code, message) = client
        .call("fjord_capture", json!({ "text": "stays inside" }))
        .await
        .unwrap_err();
    assert_eq!(code, "invalid_argument");
    assert!(message.contains("symlink"), "{message}");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn wiki_write_assigns_page_ids_itself() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let borrowed = format!("---\nid: {RAW_ID}\n---\nmine now\n");

    // A new page cannot take an id, such as a raw source's.
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": "wiki/thief.md", "content": borrowed })
            )
            .await,
        "invalid_argument"
    );
    assert!(!vault.root().join("wiki/thief.md").exists());
    let raw = client.ok("fjord_read", json!({ "id": RAW_ID })).await;
    assert_eq!(raw["path"], "stdin/cli/clip.txt");

    // Nor can a page that has none.
    vault.write("wiki/plain.md", "plain\n");
    let read = client
        .ok("fjord_read", json!({ "path": "wiki/plain.md" }))
        .await;
    assert_eq!(
        client
            .code(
                "fjord_wiki_write",
                json!({ "path": "wiki/plain.md", "content": borrowed, "base_hash": read["hash"] })
            )
            .await,
        "invalid_argument"
    );
    assert_eq!(vault.text("wiki/plain.md"), "plain\n");

    // Sending a page back as it was read, with its own id, is fine.
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    let written = client
        .ok(
            "fjord_wiki_write",
            json!({ "path": PAGE, "content": read["content"], "base_hash": read["hash"] }),
        )
        .await;
    assert_eq!(written["id"], PAGE_ID);
}

#[tokio::test]
async fn wiki_write_leaves_an_unreadable_page_for_a_person() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let pages: [(&str, &[u8], &str); 2] = [
        (
            "wiki/broken.md",
            b"---\nsensitivity: secret\ntags: one\n---\nx\n",
            "line 3",
        ),
        ("wiki/latin1.md", b"caf\xe9\n", "UTF-8"),
    ];
    for (path, bytes, why) in pages {
        fs::write(vault.root().join(path), bytes).unwrap();
        let read = client.ok("fjord_read", json!({ "path": path })).await;
        let before = (vault.subjects(), vault.uncommitted());
        let (code, message) = client
            .call(
                "fjord_wiki_write",
                json!({ "path": path, "content": "new\n", "base_hash": read["hash"] }),
            )
            .await
            .unwrap_err();
        assert_eq!(code, "invalid_argument", "{path}");
        assert!(message.contains(why), "{message}");
        assert_eq!(fs::read(vault.root().join(path)).unwrap(), bytes);
        assert_eq!((vault.subjects(), vault.uncommitted()), before);
    }

    // A label under another spelling is neither dropped nor accepted.
    let path = "wiki/capital.md";
    vault.write(path, "---\nSensitivity: secret\n---\nv1\n");
    let read = client.ok("fjord_read", json!({ "path": path })).await;
    assert_eq!(read["sensitivity"], "secret");
    let before = (vault.subjects(), vault.uncommitted());
    for (path, base_hash) in [(path, Some(&read["hash"])), ("wiki/other.md", None)] {
        let mut args = json!({
            "path": path,
            "content": "---\nSensitivity: secret\n---\nv2\n",
        });
        if let Some(hash) = base_hash {
            args["content"] = json!("---\ntitle: Capital\n---\nv2\n");
            args["base_hash"] = hash.clone();
        }
        let (code, message) = client.call("fjord_wiki_write", args).await.unwrap_err();
        assert_eq!(code, "invalid_argument", "{path}");
        assert!(message.contains("sensitivity label"), "{message}");
    }
    assert_eq!(vault.text(path), "---\nSensitivity: secret\n---\nv1\n");
    assert!(!vault.root().join("wiki/other.md").exists());
    assert_eq!((vault.subjects(), vault.uncommitted()), before);

    // A byte order mark does not hide a page's sensitivity.
    let path = "wiki/marked.md";
    vault.write(path, "\u{feff}---\nsensitivity: secret\n---\nv1\n");
    let read = client.ok("fjord_read", json!({ "path": path })).await;
    client
        .ok(
            "fjord_wiki_write",
            json!({ "path": path, "content": "v2\n", "base_hash": read["hash"] }),
        )
        .await;
    let fm = WikiNote::parse(&vault.text(path)).unwrap().frontmatter;
    assert_eq!(fm.sensitivity, Some(Sensitivity::Secret));

    // Nor in the content a client sends.
    let path = "wiki/sent.md";
    client
        .ok(
            "fjord_wiki_write",
            json!({ "path": path, "content": "\u{feff}---\nsensitivity: secret\n---\nv1\n" }),
        )
        .await;
    let text = vault.text(path);
    assert!(text.starts_with("---\n"), "{text:?}");
    assert_eq!(text.matches("---\n").count(), 2, "one block: {text:?}");
    let fm = WikiNote::parse(&text).unwrap().frontmatter;
    assert_eq!(fm.sensitivity, Some(Sensitivity::Secret));
}

#[tokio::test]
async fn writes_wait_for_git_and_then_report_a_conflict() {
    let vault = Vault::new();
    let lock = vault.root().join(".git/index.lock");
    let context = vault.context(Preset::Owner);
    let patient = vault
        .client_in(context.with_lock_wait(Duration::from_secs(20)))
        .await;
    fs::write(&lock, "").unwrap();
    let release = std::thread::spawn({
        let lock = lock.clone();
        move || {
            std::thread::sleep(Duration::from_millis(300));
            fs::remove_file(lock).unwrap();
        }
    });
    patient
        .ok(
            "fjord_wiki_write",
            json!({ "path": "wiki/new.md", "content": "x\n" }),
        )
        .await;
    release.join().unwrap();
    assert!(vault.uncommitted().is_empty());

    // Held for longer than the server waits: nothing changes.
    let client = vault.client(Preset::Owner).await;
    let read = client.ok("fjord_read", json!({ "path": PAGE })).await;
    let before = (vault.subjects(), vault.text(PAGE));
    fs::write(&lock, "").unwrap();
    for (tool, args) in [
        (
            "fjord_wiki_write",
            json!({ "path": PAGE, "content": "y\n", "base_hash": read["hash"] }),
        ),
        ("fjord_capture", json!({ "text": "z" })),
    ] {
        let (code, message) = client.call(tool, args).await.unwrap_err();
        assert_eq!(code, "conflict", "{tool}: {message}");
        assert!(message.contains("index.lock"), "{message}");
    }
    assert_eq!((vault.subjects(), vault.text(PAGE)), before);
    assert!(vault.uncommitted().is_empty());
}
