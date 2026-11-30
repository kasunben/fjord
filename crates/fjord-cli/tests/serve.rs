//! `fjord serve --stdio` protocol tests: the same handshake an MCP client
//! such as MCP Inspector performs, over newline-delimited JSON-RPC.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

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
