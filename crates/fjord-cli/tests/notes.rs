//! `fjord search` and `fjord read`: the same answers as the MCP tools, and
//! the documented exit codes.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

use common::{Server, vault};
use fjord_git::VaultLock;
use serde_json::{Value, json};

const GLACIER: &str = "wiki/ice/glacier.md";
const GLACIER_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const SECRET: &str = "wiki/ice/safe.md";
const LONG: &str = "wiki/long.md";
const ESCAPE: &str = "wiki/escape.md";
const SHARED_ID: &str = "01BX5ZZKBKACTAV9WEVGEMMVRZ";

fn command(vault: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fjord"));
    command
        .arg("--vault")
        .arg(vault)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FJORD_VAULT");
    command
}

fn fjord(vault: &Path, args: &[&str]) -> Output {
    command(vault, args).output().expect("run fjord")
}

fn stdout(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn printed_json(vault: &Path, args: &[&str]) -> Value {
    let text = stdout(fjord(vault, &[args, &["--json"][..]].concat()));
    serde_json::from_str(&text).unwrap()
}

fn page(vault: &Path, path: &str, text: &str) {
    let file = vault.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// A vault holding a little of everything search and read treat differently.
fn notes() -> (tempfile::TempDir, PathBuf) {
    let (tmp, vault) = vault();
    page(
        &vault,
        GLACIER,
        &format!(
            "---\nid: {GLACIER_ID}\ntype: concept\ntags: [ice, survey]\n\
             created: 2026-03-01T10:00:00Z\n---\n# Glacier survey\n\n\
             The glacier survey of the north arm.\n"
        ),
    );
    page(
        &vault,
        "wiki/ice/valley.md",
        "---\ntags: [ice]\n---\n# Valley\n\nA fjord is a glacier valley.\n",
    );
    page(
        &vault,
        SECRET,
        "---\nsensitivity: secret\n---\nglacier zyzzyva\n",
    );
    let long: String = (0..9000).map(|n| format!("line {n} of é\n")).collect();
    page(&vault, LONG, &long);
    page(
        &vault,
        ESCAPE,
        "# Escape\n\nglacier \u{1b}[31mred\u{1b}[0m\n",
    );
    for name in ["wiki/one.md", "wiki/two.md"] {
        page(&vault, name, &format!("---\nid: {SHARED_ID}\n---\ntwin\n"));
    }
    stdout(fjord(
        &vault,
        &["capture", "--text", "glacier sample", "--tag", "ice"],
    ));
    let scan = tmp.path().join("scan.pdf");
    fs::write(&scan, b"%PDF-1.7\n\0\x01glacier").unwrap();
    stdout(fjord(&vault, &["capture", scan.to_str().unwrap()]));
    (tmp, vault)
}

/// A tool's structured result over `serve --stdio`.
struct Mcp {
    server: Server,
    next: u64,
}

impl Mcp {
    fn start(vault: &Path) -> Self {
        let mut server = Server::start(vault);
        server.handshake();
        Self { server, next: 2 }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        let reply = self.server.request(self.next, "tools/call", params);
        self.next += 1;
        let result = &reply["result"];
        assert_ne!(result["isError"], true, "{reply}");
        result["structuredContent"].clone()
    }
}

fn paths(found: &Value) -> Vec<&str> {
    let items = found["items"].as_array().unwrap();
    items.iter().map(|i| i["path"].as_str().unwrap()).collect()
}

#[test]
fn search_gives_the_same_results_as_the_mcp_tool() {
    let (_tmp, vault) = notes();
    let mut mcp = Mcp::start(&vault);
    // Command-line arguments, the same query as tool arguments, and how many
    // hits it should find, so that no comparison is between two empty lists.
    let cases: &[(&[&str], Value, usize)] = &[
        (&["glacier"], json!({}), 4),
        (&["glacier", "--zone", "raw"], json!({"zones": ["raw"]}), 1),
        (
            &["glacier", "--zone", "wiki", "--zone", "raw"],
            json!({"zones": ["wiki", "raw"]}),
            4,
        ),
        (
            &["glacier", "--tag", "ice", "--tag", "survey"],
            json!({"tags": ["ice", "survey"]}),
            1,
        ),
        (
            &["glacier", "--type", "concept"],
            json!({"type": "concept"}),
            1,
        ),
        (
            &["glacier", "--since", "2026-03-01", "--until", "2026-03-01"],
            json!({"since": "2026-03-01", "until": "2026-03-01"}),
            1,
        ),
        (&["glacier", "--limit", "2"], json!({"limit": 2}), 2),
        (
            &["glacier", "--limit", "2", "--cursor", "c1.2"],
            json!({"limit": 2, "cursor": "c1.2"}),
            2,
        ),
        (&["zyzzyva"], json!({"query": "zyzzyva"}), 0),
    ];
    for (args, extra, hits) in cases {
        let mut arguments = json!({ "query": "glacier" });
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        let line = printed_json(&vault, &[&["search"][..], args].concat());
        assert_eq!(line, mcp.call("fjord_search", arguments), "{args:?}");
        assert_eq!(paths(&line).len(), *hits, "{args:?}: {line}");
    }

    // The two pages of two make up the four hits.
    let first = printed_json(&vault, &["search", "glacier", "--limit", "2"]);
    assert_eq!(first["next_cursor"], "c1.2");
}

#[test]
fn search_prints_results_for_people() {
    let (_tmp, vault) = notes();
    let text = stdout(fjord(&vault, &["search", "glacier", "--type", "concept"]));
    assert!(
        text.starts_with(&format!("{GLACIER}  Glacier survey\n    ")),
        "{text}"
    );
    assert!(text.contains("[glacier]"), "{text}");

    let all = stdout(fjord(&vault, &["search", "glacier"]));
    assert!(!all.contains('\u{1b}'), "no escape sequences: {all:?}");
    let some = stdout(fjord(&vault, &["search", "glacier", "--limit", "1"]));
    assert!(
        some.ends_with("More matches: add --cursor c1.1\n"),
        "{some}"
    );
    assert_eq!(
        stdout(fjord(&vault, &["search", "zyzzyva"])),
        "No matches.\n",
        "secret notes are not searched"
    );
}

#[test]
fn read_gives_the_same_notes_as_the_mcp_tool() {
    let (_tmp, vault) = notes();
    let mut mcp = Mcp::start(&vault);
    let raw = mcp.call("fjord_search", json!({"query": "sample", "zones": ["raw"]}));
    let capture = paths(&raw)[0].to_string();
    let listed = mcp.call("fjord_list", json!({"zones": ["raw"]}));
    let scan = paths(&listed)
        .into_iter()
        .find(|p| p.ends_with(".pdf"))
        .unwrap()
        .to_string();

    for path in [GLACIER, SECRET, ESCAPE, LONG, &capture, &scan] {
        let line = printed_json(&vault, &["read", path]);
        assert_eq!(
            line,
            mcp.call("fjord_read", json!({"path": path})),
            "{path}"
        );
        assert_eq!(line["path"], path);
        if let Some(id) = line["id"].as_str() {
            let by_id = printed_json(&vault, &["read", id]);
            assert_eq!(by_id, mcp.call("fjord_read", json!({"id": id})), "{path}");
            assert_eq!(by_id, line);
        }
    }
    let secret = printed_json(&vault, &["read", SECRET]);
    assert_eq!(secret["sensitivity"], "secret");
    assert!(secret["content"].as_str().unwrap().contains("zyzzyva"));

    // A long note comes in the same parts, which make up the whole file.
    let mut part = printed_json(&vault, &["read", LONG]);
    let mut joined = part["content"].as_str().unwrap().to_string();
    let mut parts = 1;
    while let Some(cursor) = part["next_cursor"].as_str().map(str::to_string) {
        part = printed_json(&vault, &["read", LONG, "--cursor", &cursor]);
        let arguments = json!({"path": LONG, "cursor": cursor});
        assert_eq!(part, mcp.call("fjord_read", arguments));
        joined.push_str(part["content"].as_str().unwrap());
        parts += 1;
    }
    assert!(parts > 2, "{parts}");
    assert_eq!(joined, fs::read_to_string(vault.join(LONG)).unwrap());
}

#[test]
fn read_prints_the_whole_note_as_it_is_when_piped() {
    let (_tmp, vault) = notes();
    for path in [GLACIER, LONG, ESCAPE] {
        let out = fjord(&vault, &["read", path]);
        assert!(out.status.success());
        assert_eq!(out.stdout, fs::read(vault.join(path)).unwrap(), "{path}");
    }
    assert_eq!(
        fjord(&vault, &["read", GLACIER_ID]).stdout,
        fs::read(vault.join(GLACIER)).unwrap()
    );

    let listed = stdout(fjord(&vault, &["search", "sample", "--json"]));
    let found: Value = serde_json::from_str(&listed).unwrap();
    let capture = paths(&found)[0];
    assert_eq!(stdout(fjord(&vault, &["read", capture])), "glacier sample");

    let scan = fs::read_dir(vault.join("raw/cli"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|name| name.ends_with(".pdf"))
        .unwrap();
    let text = stdout(fjord(&vault, &["read", &format!("raw/cli/{scan}")]));
    assert!(text.contains("No text can be read"), "{text}");
    assert!(text.contains("Sensitivity  private\n"), "{text}");
    assert!(text.contains("Was          scan.pdf\n"), "{text}");
    assert!(!text.contains("%PDF"), "{text}");
}

#[test]
fn a_reader_that_stops_early_is_not_an_error() {
    let (_tmp, vault) = notes();
    let mut child = command(&vault, &["read", LONG])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The note is larger than a pipe holds, so a write meets the closed end.
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn failures_have_the_documented_exit_codes() {
    let (_tmp, vault) = notes();
    let failed = |args: &[&str], code: i32, said: &str| {
        let out = fjord(&vault, args);
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {error}");
        assert!(error.contains(said), "{args:?}: {error}");
        assert!(out.stdout.is_empty(), "{args:?}");
    };

    for missing in [
        "wiki/none.md",
        "fjord.json",
        "../x.md",
        "01ARZ3NDEKTSV4RRFFQ69G5FAA",
    ] {
        failed(&["read", missing], 5, "note not found: ");
        failed(&["read", missing, "--json"], 5, "note not found: ");
    }
    failed(&["read", SHARED_ID], 3, "wiki/one.md, wiki/two.md");

    failed(&["search", "  "], 2, "at least one word");
    failed(&["search", "a", "--limit", "0"], 2, "limit");
    failed(&["search", "a", "--zone", "nowhere"], 2, "raw, wiki or out");
    failed(&["search", "a", "--since", "yesterday"], 2, "since");
    failed(&["search", "a", "--cursor", "7"], 2, "cursor");
    failed(&["read", GLACIER, "--cursor", "c1.0"], 2, "needs --json");
    failed(
        &["read", GLACIER, "--json", "--cursor", "c1.99999"],
        2,
        "cursor",
    );

    // Another writer holds the vault for longer than we wait.
    let _held = VaultLock::acquire(&vault, Duration::from_secs(5)).unwrap();
    for args in [&["search", "glacier"][..], &["read", GLACIER_ID]] {
        let out = command(&vault, args)
            .env("FJORD_LOCK_WAIT_MS", "50")
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(4), "{args:?}: {error}");
    }
    // Reading by path needs no lock.
    stdout(fjord(&vault, &["read", GLACIER]));
}
