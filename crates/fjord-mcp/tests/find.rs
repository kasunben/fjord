//! `fjord_search`, `fjord_list`, `fjord_read` and `fjord_status` over MCP,
//! against a fixture vault.

mod common;

use std::fs;

use common::{PAGE_ID, RAW_ID, Vault, paths};
use fjord_core::access::Preset;
use fjord_mcp::tools::MAX_READ_BYTES;
use serde_json::{Value, json};

fn sorted(mut list: Vec<&str>) -> Vec<&str> {
    list.sort_unstable();
    list
}

#[tokio::test]
async fn search_ranks_hits_from_every_zone_and_skips_secrets() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;

    let page = client.ok("fjord_search", json!({ "query": "fjord" })).await;
    assert_eq!(
        sorted(paths(&page)),
        [
            "out/itinerary.json",
            "stdin/cli/clip.txt",
            "wiki/concepts/fjords.md",
            "wiki/journal/trip.md",
        ]
    );
    let first = &page["items"][0];
    assert!(first["title"].as_str().unwrap().contains("Fjord"), "{page}");
    assert!(first["snippet"].as_str().unwrap().contains('['), "{page}");
    assert!(page.get("next_cursor").is_none());
    let scores: Vec<f64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["score"].as_f64().unwrap())
        .collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");

    // Uncommitted work is searchable at once.
    vault.write("wiki/new.md", "A narwhal in the fjord.\n");
    let page = client
        .ok("fjord_search", json!({ "query": "narwhal" }))
        .await;
    assert_eq!(paths(&page), ["wiki/new.md"]);
}

#[tokio::test]
async fn search_filters_and_pages() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let find = async |extra: Value| {
        let mut args = json!({ "query": "fjord" });
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        client.ok("fjord_search", args).await
    };

    let page = find(json!({ "zones": ["raw", "out"] })).await;
    assert_eq!(
        sorted(paths(&page)),
        ["out/itinerary.json", "stdin/cli/clip.txt"]
    );
    let page = find(json!({ "tags": ["geography"] })).await;
    assert_eq!(paths(&page), ["wiki/concepts/fjords.md"]);
    let page = find(json!({ "type": "concept" })).await;
    assert_eq!(paths(&page), ["wiki/concepts/fjords.md"]);
    let page = find(json!({ "since": "2026-12-01" })).await;
    assert_eq!(paths(&page), ["wiki/concepts/fjords.md"]);
    // A bare day includes all of it.
    let page = find(json!({ "until": "2026-11-30" })).await;
    assert_eq!(paths(&page), ["stdin/cli/clip.txt"]);

    let mut seen = Vec::new();
    let mut cursor = Value::Null;
    let mut pages = 0;
    loop {
        let mut args = json!({ "limit": 3 });
        if !cursor.is_null() {
            args["cursor"] = cursor;
        }
        let page = find(args).await;
        seen.extend(paths(&page).into_iter().map(str::to_string));
        pages += 1;
        match page.get("next_cursor") {
            Some(next) => cursor = next.clone(),
            None => break,
        }
    }
    assert_eq!(pages, 2);
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 4);
}

#[tokio::test]
async fn search_rejects_bad_arguments() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    for args in [
        json!({}),
        json!({ "query": "  " }),
        json!({ "query": "a\u{0}b" }),
        json!({ "query": "x", "zones": ["attic"] }),
        json!({ "query": "x", "tags": ["#no"] }),
        json!({ "query": "x", "type": "Not A Type" }),
        json!({ "query": "x", "since": "yesterday" }),
        json!({ "query": "x", "limit": 0 }),
        json!({ "query": "x", "cursor": "nope" }),
        // No client may pick its own access.
        json!({ "query": "x", "preset": "owner" }),
    ] {
        assert_eq!(
            client.code("fjord_search", args.clone()).await,
            "invalid_argument",
            "{args}"
        );
    }
}

#[tokio::test]
async fn list_browses_by_zone_folder_and_tag() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;

    let page = client.ok("fjord_list", json!({})).await;
    assert_eq!(
        paths(&page),
        [
            "out/brochure.pdf",
            "out/itinerary.json",
            "stdin/cli/clip.txt",
            "wiki/bank.md",
            "wiki/concepts/fjords.md",
            "wiki/journal/trip.md",
        ],
        "every note, without sidecars, dotfiles or the manifest"
    );
    let items = page["items"].as_array().unwrap();
    assert_eq!(items[0]["title"], "brochure.pdf");
    assert_eq!(items[3]["sensitivity"], "secret");
    assert_eq!(items[3]["title"], "bank.md", "no text from a secret note");
    assert_eq!(items[4]["id"], PAGE_ID);
    assert_eq!(items[4]["type"], "concept");

    let page = client
        .ok("fjord_list", json!({ "folder": "wiki/concepts/" }))
        .await;
    assert_eq!(paths(&page), ["wiki/concepts/fjords.md"]);
    let page = client.ok("fjord_list", json!({ "zones": ["raw"] })).await;
    assert_eq!(paths(&page), ["stdin/cli/clip.txt"]);
    let page = client.ok("fjord_list", json!({ "tags": ["clips"] })).await;
    assert_eq!(paths(&page), ["stdin/cli/clip.txt"]);
    let page = client
        .ok("fjord_list", json!({ "folder": "wiki/none" }))
        .await;
    assert!(paths(&page).is_empty());

    let first = client.ok("fjord_list", json!({ "limit": 4 })).await;
    let rest = client
        .ok(
            "fjord_list",
            json!({ "limit": 4, "cursor": first["next_cursor"] }),
        )
        .await;
    assert_eq!(paths(&first).len(), 4);
    assert_eq!(
        paths(&rest),
        ["wiki/concepts/fjords.md", "wiki/journal/trip.md"]
    );
    assert!(rest.get("next_cursor").is_none());

    assert_eq!(
        client
            .code("fjord_list", json!({ "folder": "wiki/../keys" }))
            .await,
        "invalid_argument"
    );
}

#[tokio::test]
async fn read_returns_text_metadata_and_hash_by_path_or_id() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;

    let path = "wiki/concepts/fjords.md";
    let note = client.ok("fjord_read", json!({ "path": path })).await;
    assert_eq!(note["content"], vault.text(path), "frontmatter included");
    assert_eq!(note["title"], "Fjords of Norway");
    assert_eq!(note["zone"], "wiki");
    assert_eq!(note["id"], PAGE_ID);
    assert_eq!(note["tags"], json!(["geography"]));
    assert_eq!(note["sensitivity"], "private");
    let oid = vault.git.run("hash-object", [path]).unwrap();
    assert_eq!(note["hash"], oid.trim());
    let by_id = client.ok("fjord_read", json!({ "id": PAGE_ID })).await;
    assert_eq!(by_id, note);

    // The hash follows uncommitted edits.
    vault.write(path, "changed\n");
    let changed = client.ok("fjord_read", json!({ "path": path })).await;
    assert_ne!(changed["hash"], note["hash"]);
    assert_eq!(changed["content"], "changed\n");

    let raw = client.ok("fjord_read", json!({ "id": RAW_ID })).await;
    assert_eq!(raw["path"], "stdin/cli/clip.txt");
    assert_eq!(raw["title"], "Glacier Article");
    assert_eq!(raw["source"]["client"], "cli");
    assert_eq!(raw["source"]["original_name"], "Glacier Article.txt");

    // The owner may open a secret note by path.
    let secret = client
        .ok("fjord_read", json!({ "path": "wiki/bank.md" }))
        .await;
    assert_eq!(secret["sensitivity"], "secret");
    assert!(secret["content"].as_str().unwrap().contains("1234"));
}

#[tokio::test]
async fn read_gives_metadata_only_for_binary_files() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let note = client
        .ok("fjord_read", json!({ "path": "out/brochure.pdf" }))
        .await;
    assert_eq!(note["content"], Value::Null);
    assert_eq!(note["title"], "brochure");
    assert_eq!(note["size"], 10);
    // Neither is a text file with bytes that are not UTF-8.
    fs::write(vault.root().join("out/latin1.txt"), b"caf\xe9").unwrap();
    let note = client
        .ok("fjord_read", json!({ "path": "out/latin1.txt" }))
        .await;
    assert_eq!(note["content"], Value::Null);
}

#[tokio::test]
async fn read_sends_long_notes_in_parts() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let long = "fjörd ".repeat(MAX_READ_BYTES / 3);
    vault.write("wiki/long.md", &long);

    let mut text = String::new();
    let mut args = json!({ "path": "wiki/long.md" });
    let mut parts = 0;
    loop {
        let note = client.ok("fjord_read", args.clone()).await;
        let part = note["content"].as_str().unwrap();
        assert!(part.len() <= MAX_READ_BYTES);
        text.push_str(part);
        parts += 1;
        match note.get("next_cursor") {
            Some(next) => args["cursor"] = next.clone(),
            None => break,
        }
    }
    assert!(parts > 1);
    assert_eq!(text, long);
}

#[tokio::test]
async fn read_only_opens_notes_inside_the_zones() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    vault.write("wiki/.draft.md", "hidden");
    vault.write("wiki/private/diary.md", "ignored");
    let rules = vault.text(".fjordignore");
    vault.write(".fjordignore", &format!("{rules}\nwiki/private/\n"));
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("creds.md"), "hunter2").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(
            outside.path().join("creds.md"),
            vault.root().join("wiki/link.md"),
        )
        .unwrap();
        symlink(outside.path(), vault.root().join("wiki/linked")).unwrap();
    }

    for path in [
        "fjord.json",
        ".fjord/device.json",
        ".git/config",
        "wiki/../fjord.json",
        "/etc/hosts",
        "wiki//concepts/fjords.md",
        "wiki/concepts",
        "wiki/.draft.md",
        "wiki/private/diary.md",
        "wiki/Private/diary.md",
        "wiki/Concepts/fjords.md",
        "stdin/cli/clip.txt.meta.json",
        "stdin/cli/CLIP.TXT.META.JSON",
        "raw/cli/clip.txt",
        "wiki/missing.md",
        "wiki/link.md",
        "wiki/linked/creds.md",
        ":(glob)wiki/**",
    ] {
        assert_eq!(
            client.code("fjord_read", json!({ "path": path })).await,
            "not_found",
            "{path}"
        );
    }
    for args in [
        json!({}),
        json!({ "path": "wiki/journal/trip.md", "id": PAGE_ID }),
        json!({ "id": "not-an-id" }),
        json!({ "path": "wiki/journal/trip.md", "cursor": "c1.9999" }),
    ] {
        assert_eq!(
            client.code("fjord_read", args.clone()).await,
            "invalid_argument",
            "{args}"
        );
    }
    assert_eq!(
        client
            .code("fjord_read", json!({ "id": "01JDX5Z0000000000000000001" }))
            .await,
        "not_found"
    );

    // An id used twice is reported with the paths to choose from.
    vault.write("wiki/copy.md", &vault.text("wiki/concepts/fjords.md"));
    let (code, message) = client
        .call("fjord_read", json!({ "id": PAGE_ID }))
        .await
        .unwrap_err();
    assert_eq!(code, "conflict");
    assert!(message.contains("wiki/copy.md"), "{message}");
}

#[tokio::test]
async fn reading_tools_answer_only_the_owner_for_now() {
    let vault = Vault::new();
    for preset in [
        Preset::Curator,
        Preset::Capture,
        Preset::Assistant,
        Preset::Reader,
    ] {
        let client = vault.client(preset).await;
        for (tool, args) in [
            ("fjord_search", json!({ "query": "fjord" })),
            ("fjord_list", json!({})),
            ("fjord_read", json!({ "path": "wiki/journal/trip.md" })),
            // Refused before the arguments are even looked at.
            ("fjord_read", json!({ "nonsense": true })),
        ] {
            let (code, message) = client.call(tool, args).await.unwrap_err();
            assert_eq!(code, "not_found", "{preset:?} {tool}");
            assert_eq!(message, format!("{tool} not found"));
        }
    }
}

#[tokio::test]
async fn status_is_full_for_the_owner_and_counts_only_for_others() {
    let vault = Vault::new();
    let owner = vault.client(Preset::Owner).await;
    let status = owner.ok("fjord_status", json!({})).await;
    assert_eq!(status["vault_id"], "01JDX5W6Q8T2Z3N4M5P6R7S8T9");
    assert_eq!(status["device"]["device_id"], "k7f3ab");
    assert_eq!(
        status["zones"]["raw"],
        json!({ "folder": "stdin", "files": 1 })
    );
    assert_eq!(status["zones"]["wiki"]["files"], 3);

    for preset in [Preset::Capture, Preset::Assistant, Preset::Reader] {
        let client = vault.client(preset).await;
        let status = client.ok("fjord_status", json!({})).await;
        let keys: Vec<&String> = status.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["zones"], "{preset:?}");
    }
}

#[tokio::test]
async fn a_busy_vault_is_a_conflict() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let _held = fjord_git::VaultLock::acquire(vault.root(), std::time::Duration::ZERO).unwrap();
    assert_eq!(
        client
            .code("fjord_search", json!({ "query": "fjord" }))
            .await,
        "conflict"
    );
}

#[tokio::test]
async fn unreadable_secret_pages_are_listed_as_secret_and_not_searched() {
    let vault = Vault::new();
    vault.write(
        "wiki/marked.md",
        "\u{feff}---\nsensitivity: secret\n---\nzyzzyva\n",
    );
    vault.write("wiki/typo.md", "---\nsensitivity: secrt\n---\nzyzzyva\n");
    let client = vault.client(Preset::Owner).await;

    let found = client
        .ok("fjord_search", json!({ "query": "zyzzyva" }))
        .await;
    assert!(paths(&found).is_empty(), "{found}");
    for path in ["wiki/marked.md", "wiki/typo.md"] {
        let listed = client.ok("fjord_list", json!({ "folder": "wiki" })).await;
        let item = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"] == path)
            .unwrap();
        assert_eq!(item["sensitivity"], "secret", "{item}");
        // The title is the file name, not text from the page.
        assert!(path.ends_with(item["title"].as_str().unwrap()), "{item}");
        let read = client.ok("fjord_read", json!({ "path": path })).await;
        assert_eq!(read["sensitivity"], "secret", "{read}");
    }
}

#[tokio::test]
async fn raw_files_with_unreadable_sidecars_are_secret() {
    let vault = Vault::new();
    for path in ["stdin/cli/broken.md", "stdin/cli/broken.pdf"] {
        vault.write(path, "zyzzyva\n");
        vault.write(
            &format!("{path}.meta.json"),
            &format!("{{\"id\":\"{RAW_ID}\",\"sensitivity\":\"secret\""),
        );
    }
    let client = vault.client(Preset::Owner).await;

    let found = client
        .ok("fjord_search", json!({ "query": "zyzzyva" }))
        .await;
    assert!(paths(&found).is_empty(), "{found}");
    let listed = client.ok("fjord_list", json!({ "zones": ["raw"] })).await;
    for path in ["stdin/cli/broken.md", "stdin/cli/broken.pdf"] {
        let item = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"] == path)
            .unwrap();
        assert_eq!(item["sensitivity"], "secret", "{item}");
        let read = client.ok("fjord_read", json!({ "path": path })).await;
        assert_eq!(read["sensitivity"], "secret", "{read}");
        for absent in ["id", "source", "date"] {
            assert!(read.get(absent).is_none(), "{absent}: {read}");
        }
    }
}

#[tokio::test]
async fn reading_tools_leave_gits_index_alone() {
    let vault = Vault::new();
    let client = vault.client(Preset::Owner).await;
    let index = vault.root().join(".git/index");
    let before = fs::read(&index).unwrap();
    for (tool, args) in [
        ("fjord_search", json!({ "query": "fjord" })),
        ("fjord_list", json!({})),
        ("fjord_status", json!({})),
    ] {
        // A tracked file with a new time makes `git status` want to rewrite
        // the index, taking the lock your own commit needs.
        fs::File::options()
            .write(true)
            .open(vault.root().join("wiki/journal/trip.md"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
            .unwrap();
        client.ok(tool, args).await;
        assert!(
            fs::read(&index).unwrap() == before,
            "{tool} rewrote the index"
        );
    }
}
