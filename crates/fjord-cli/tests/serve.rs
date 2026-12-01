//! `fjord serve` tests: the handshake an MCP client such as MCP Inspector
//! performs over stdio, and starting, using and stopping the HTTP server.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Output, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use fjord_mcp::token::{TOKENS_FILE, Tokens};
use serde_json::{Value, json};

fn vault() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("v");
    let out = Command::new(env!("CARGO_BIN_EXE_fjord"))
        .args(["-q", "init", vault.to_str().unwrap()])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success());
    (tmp, vault)
}

/// A running `fjord serve --stdio` with its output read on a thread.
struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Server {
    fn start(vault: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fjord"))
            .args(["--vault", vault.to_str().unwrap(), "serve", "--stdio"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
        }
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(20))
            .expect("the server answered in time");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON ({e}): {line}"))
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let reply = self.recv();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn handshake(&mut self) -> Value {
        let reply = self.request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "fjord-test", "version": "0" }
            }),
        );
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        reply
    }

    /// Close standard input and wait for the server to exit.
    fn finish(mut self) -> std::process::ExitStatus {
        drop(self.stdin.take());
        for _ in 0..200 {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        panic!("the server did not exit after its input closed");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
fn client_connects_lists_tools_and_calls_status() {
    let (_tmp, vault) = vault();
    let mut server = Server::start(&vault);

    let init = server.handshake();
    let result = &init["result"];
    assert_eq!(result["serverInfo"]["name"], "fjord", "{init}");
    assert!(result["capabilities"]["tools"].is_object(), "{init}");
    assert!(result["instructions"].as_str().unwrap().contains("raw"));

    let list = server.request(2, "tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "fjord_capture",
            "fjord_list",
            "fjord_read",
            "fjord_search",
            "fjord_status",
            "fjord_wiki_write",
        ],
        "the MVP tools"
    );
    for tool in list["result"]["tools"].as_array().unwrap() {
        assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
        assert_eq!(tool["inputSchema"]["type"], "object");
    }

    let call = server.request(
        3,
        "tools/call",
        json!({ "name": "fjord_status", "arguments": {} }),
    );
    let content = &call["result"]["structuredContent"];
    assert_ne!(call["result"]["isError"], true, "{call}");
    let manifest = std::fs::read_to_string(vault.join("fjord.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(content["vault_id"], manifest["vault_id"]);
    assert_eq!(content["zones"]["wiki"]["folder"], "wiki");

    assert!(
        server.finish().success(),
        "clean exit when the client leaves"
    );
}

#[test]
fn unknown_tools_are_refused() {
    let (_tmp, vault) = vault();
    let mut server = Server::start(&vault);
    server.handshake();
    let reply = server.request(
        2,
        "tools/call",
        json!({ "name": "fjord_delete_everything", "arguments": {} }),
    );
    let refused = reply.get("error").is_some() || reply["result"]["isError"] == true;
    assert!(refused, "{reply}");
}

#[test]
fn serve_outside_a_vault_fails_before_speaking_mcp() {
    let tmp = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fjord"))
        .args(["serve", "--stdio"])
        .current_dir(tmp.path())
        .env_remove("FJORD_VAULT")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "nothing on the protocol channel");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not inside a Fjord vault"));
}

/// `fjord serve` with `args`, its output captured and no terminal.
fn serve_command(vault: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fjord"));
    command
        .args(["--vault", vault.to_str().unwrap(), "serve"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Run a `serve` that should stop by itself.
fn serve_and_exit(vault: &Path, args: &[&str]) -> (Output, String) {
    let mut child = serve_command(vault, args).spawn().unwrap();
    for _ in 0..200 {
        if child.try_wait().unwrap().is_some() {
            let out = child.wait_with_output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            return (out, stderr);
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    panic!("serve {args:?} kept running");
}

fn token(vault: &Path) -> String {
    Tokens::of(vault)
        .create_owner(Duration::ZERO)
        .unwrap()
        .expect("a new token")
        .to_string()
}

/// One HTTP request to the server, returning the whole response.
fn post(address: &str, token: Option<&str>) -> String {
    post_as(address, address, token)
}

/// The same, calling the server `host`.
fn post_as(address: &str, host: &str, token: Option<&str>) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": { "name": "fjord_status", "arguments": {} } })
    .to_string();
    let authorization =
        token.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\n{authorization}\
         Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
         MCP-Protocol-Version: 2025-06-18\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[cfg(unix)]
#[test]
fn http_serves_clients_holding_the_token_until_asked_to_stop() {
    let (_tmp, vault) = vault();
    let token = token(&vault);
    let allowed = [
        "--allow-host",
        "host.docker.internal",
        "--allow-host",
        "fjord.test",
    ];
    let mut child = serve_command(&vault, &[&["--http", "127.0.0.1:0"][..], &allowed].concat())
        .env("FJORD_LOCK_WAIT_MS", "2000")
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let ready = lines.recv_timeout(Duration::from_secs(20)).unwrap();
    let address = ready
        .strip_prefix("Listening on http://")
        .and_then(|rest| rest.strip_suffix("/mcp"))
        .unwrap_or_else(|| panic!("unexpected: {ready}"))
        .to_string();
    assert!(address.starts_with("127.0.0.1:"), "{address}");

    let answered = post(&address, Some(&token));
    assert!(answered.starts_with("HTTP/1.1 200"), "{answered}");
    assert!(answered.contains("\"zones\""), "{answered}");
    let refused = post(&address, None);
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    for (host, status) in [
        ("host.docker.internal:8742", "200"),
        ("fjord.test", "200"),
        ("evil.example", "403"),
    ] {
        let reply = post_as(&address, host, Some(&token));
        assert!(
            reply.starts_with(&format!("HTTP/1.1 {status}")),
            "{host}: {reply}"
        );
    }

    let signalled = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(signalled.success());
    let mut status = None;
    for _ in 0..200 {
        status = child.try_wait().unwrap();
        if status.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    assert!(status.expect("it stopped").success());
    // The reader ends with the process, so this is everything it said.
    let rest: Vec<String> = lines.iter().collect();
    // Four waits of 2 s and 30 s more.
    assert_eq!(
        rest,
        ["Stopping: finishing requests in progress (up to 38 s)."]
    );
    // The token is never written out again.
    assert!(rest.iter().all(|line| !line.contains(&token)), "{rest:?}");
}

#[test]
fn http_makes_no_token_without_a_terminal_to_show_it_on() {
    let (_tmp, vault) = vault();
    let (out, stderr) = serve_and_exit(&vault, &["--http", "127.0.0.1:0"]);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("in a terminal"), "{stderr}");
    assert!(!stderr.contains("fjord_"), "{stderr}");
    assert!(out.stdout.is_empty());
    assert!(!vault.join(TOKENS_FILE).exists());
}

#[test]
fn http_listens_beyond_loopback_only_when_exposing_is_asked_for() {
    let (_tmp, vault) = vault();
    // Only the refusal is tested: a test must not open the machine up.
    for address in ["0.0.0.0:0", "192.0.2.1:8742", "[::]:0"] {
        let (out, stderr) = serve_and_exit(&vault, &["--http", address]);
        assert_eq!(out.status.code(), Some(2), "{address}: {stderr}");
        assert!(stderr.contains("--expose"), "{stderr}");
    }
    assert!(!vault.join(TOKENS_FILE).exists());
}

#[test]
fn bad_http_flags_are_usage_errors() {
    let (_tmp, vault) = vault();
    for args in [
        &["--expose"][..],
        &["--stdio", "--expose"],
        &["--stdio", "--http"],
        &["--http", "nonsense"],
        &["--http", "localhost:8742"],
        &["--http", "127.0.0.1"],
        &["--allow-host", "fjord.test"],
        &["--stdio", "--allow-host", "fjord.test"],
        &["--http", "--expose", "--allow-host", "fjord.test"],
        &["--http", "--allow-host"],
        &["--http", "--allow-host", ""],
        &["--http", "--allow-host", "*"],
        &["--http", "--allow-host", "fjord.test:8742"],
        &["--http", "--allow-host", "http://fjord.test"],
    ] {
        let (out, stderr) = serve_and_exit(&vault, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
    }
}

#[test]
fn http_reports_an_address_already_in_use() {
    let (_tmp, vault) = vault();
    token(&vault);
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let (out, stderr) = serve_and_exit(&vault, &["--http", &address]);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("cannot listen on {address}")),
        "{stderr}"
    );
}

#[test]
fn http_refuses_to_start_with_an_unusable_token_file() {
    let (_tmp, vault) = vault();
    std::fs::write(vault.join(TOKENS_FILE), "{}").unwrap();
    let (out, stderr) = serve_and_exit(&vault, &["--http", "127.0.0.1:0"]);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("Delete it"), "{stderr}");
}
