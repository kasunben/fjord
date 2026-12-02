//! The HTTP transport against a fixture vault: who gets in, what they may
//! do, and how the server stops.

mod common;

use std::{fs, net::SocketAddr, time::Duration};

use common::Vault;
use fjord_core::access::Preset;
use fjord_git::VaultLock;
use fjord_mcp::{
    http::{HttpOptions, HttpServer},
    token::{TOKENS_FILE, Tokens},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::oneshot,
    task::JoinHandle,
};

/// A running server for a fixture vault, and its token.
struct Server {
    addr: SocketAddr,
    token: String,
    stop: oneshot::Sender<()>,
    stopped: JoinHandle<()>,
}

async fn start(vault: &Vault) -> Server {
    start_with(vault, HttpOptions::default()).await
}

async fn start_with(vault: &Vault, options: HttpOptions) -> Server {
    start_waiting(vault, options, Duration::from_secs(20)).await
}

/// A server whose tools wait up to `lock_wait` for the vault and for Git.
async fn start_waiting(vault: &Vault, options: HttpOptions, lock_wait: Duration) -> Server {
    let token = Tokens::of(vault.root())
        .create_owner(Duration::ZERO)
        .unwrap()
        .expect("a new token")
        .to_string();
    // A preset that may not read notes: only the token's preset counts.
    let context = vault.context(Preset::Reader).with_lock_wait(lock_wait);
    let server = HttpServer::bind(context, "127.0.0.1:0".parse().unwrap(), &options)
        .await
        .unwrap();
    let addr = server.local_addr();
    let (stop, stop_asked) = oneshot::channel::<()>();
    let stopped = tokio::spawn(server.run(async {
        let _ = stop_asked.await;
    }));
    Server {
        addr,
        token,
        stop,
        stopped,
    }
}

/// An HTTP request on its own connection.
#[derive(Clone)]
struct Request {
    method: &'static str,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: String,
}

struct Reply {
    status: u16,
    headers: String,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

impl Server {
    /// A POST of one MCP message, as a client holding the token sends it.
    fn post(&self, message: Value) -> Request {
        Request {
            method: "POST",
            path: "/mcp".into(),
            headers: vec![
                ("Host", self.addr.to_string()),
                ("Authorization", format!("Bearer {}", self.token)),
                ("Content-Type", "application/json".into()),
                ("Accept", "application/json, text/event-stream".into()),
                ("MCP-Protocol-Version", "2025-06-18".into()),
            ],
            body: message.to_string(),
        }
    }

    async fn send(&self, request: Request) -> Reply {
        send(self.addr, request).await
    }

    /// Call a tool and return its result.
    async fn call(&self, name: &str, arguments: Value) -> Value {
        let reply = self.send(self.post(tool_call(name, arguments))).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()["result"].clone()
    }
}

async fn send(addr: SocketAddr, request: Request) -> Reply {
    let mut text = format!("{} {} HTTP/1.1\r\n", request.method, request.path);
    for (name, value) in &request.headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        request.body.len(),
        request.body
    ));
    let mut stream = TcpStream::connect(addr).await.unwrap();
    // A server may answer, and close, before it has read everything.
    let _ = stream.write_all(text.as_bytes()).await;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw).await;
    let raw = String::from_utf8(raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response");
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    Reply {
        status,
        headers: head.to_ascii_lowercase(),
        body: body.to_string(),
    }
}

fn tool_call(name: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": name, "arguments": arguments } })
}

fn with(mut request: Request, name: &'static str, value: &str) -> Request {
    request.headers.retain(|(n, _)| *n != name);
    request.headers.push((name, value.to_string()));
    request
}

fn without(mut request: Request, name: &str) -> Request {
    request.headers.retain(|(n, _)| *n != name);
    request
}

/// What would change if a refused capture had run.
fn history(vault: &Vault) -> (Vec<String>, Vec<String>) {
    (vault.subjects(), vault.uncommitted())
}

#[tokio::test]
async fn a_client_with_the_token_uses_the_tools_as_the_owner() {
    let vault = Vault::new();
    let server = start(&vault).await;

    let reply = server
        .send(server.post(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                        "clientInfo": { "name": "test", "version": "0" } }
        })))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["result"]["serverInfo"]["name"], "fjord");
    assert!(
        !reply.headers.contains("mcp-session-id"),
        "no sessions: {}",
        reply.headers
    );
    let notified = server
        .send(server.post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })))
        .await;
    assert_eq!(notified.status, 202, "{}", notified.body);

    let listed = server
        .send(server.post(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })))
        .await;
    let tools = listed.json()["result"]["tools"].as_array().unwrap().len();
    assert_eq!(tools, 6, "{}", listed.body);

    // Only the owner may read a secret page.
    let read = server
        .call("fjord_read", json!({ "path": "wiki/bank.md" }))
        .await;
    assert_eq!(read["structuredContent"]["sensitivity"], "secret", "{read}");
    let captured = server
        .call("fjord_capture", json!({ "text": "over http" }))
        .await;
    let path = captured["structuredContent"]["path"].as_str().unwrap();
    assert_eq!(vault.text(path), "over http");
    assert!(vault.uncommitted().is_empty());
}

#[tokio::test]
async fn requests_without_the_token_are_refused() {
    let vault = Vault::new();
    let server = start(&vault).await;
    let capture = server.post(tool_call("fjord_capture", json!({ "text": "x" })));
    let token = server.token.clone();
    let before = history(&vault);

    let mut refused = vec![without(capture.clone(), "Authorization")];
    for value in [
        "",
        "Bearer",
        "Bearer wrong",
        &token,
        &format!("Basic {token}"),
        &format!("Bearer{token}"),
        &format!("Bearer {token}x"),
        &format!("Bearer {token} {token}"),
    ] {
        refused.push(with(capture.clone(), "Authorization", value));
    }
    // Two headers, even if one of them is right.
    let mut twice = capture.clone();
    twice.headers.push(("Authorization", "Bearer wrong".into()));
    refused.push(twice);
    // A token in the address does not count.
    let mut in_query = without(capture.clone(), "Authorization");
    in_query.path = format!("/mcp?token={token}&access_token={token}");
    refused.push(in_query);
    for method in ["GET", "DELETE", "OPTIONS", "PUT"] {
        let mut other = without(capture.clone(), "Authorization");
        other.method = method;
        other.headers.push(("Mcp-Session-Id", "abc".into()));
        refused.push(other);
    }

    for request in refused {
        let shown = format!("{} {:?}", request.method, request.headers);
        let reply = server.send(request).await;
        assert_eq!(reply.status, 401, "{shown}: {}", reply.body);
        assert!(
            reply.headers.contains("www-authenticate: bearer"),
            "{}",
            reply.headers
        );
        assert!(!reply.body.contains("fjord_"), "{}", reply.body);
    }
    assert_eq!(history(&vault), before);

    // The scheme's name is not case sensitive.
    let lower = with(capture, "Authorization", &format!("bearer {token}"));
    assert_eq!(server.send(lower).await.status, 200);
}

#[tokio::test]
async fn a_removed_token_stops_working_at_once() {
    let vault = Vault::new();
    let server = start(&vault).await;
    let status = server.post(tool_call("fjord_status", json!({})));
    assert_eq!(server.send(status.clone()).await.status, 200);
    let path = vault.root().join(TOKENS_FILE);
    let stored = fs::read_to_string(&path).unwrap();
    fs::write(&path, "{}").unwrap();
    assert_eq!(server.send(status.clone()).await.status, 401);
    fs::remove_file(&path).unwrap();
    assert_eq!(server.send(status.clone()).await.status, 401);
    fs::write(&path, stored).unwrap();
    assert_eq!(server.send(status).await.status, 200);
}

#[tokio::test]
async fn browser_pages_and_foreign_host_names_are_refused() {
    let vault = Vault::new();
    let server = start(&vault).await;
    let capture = server.post(tool_call("fjord_capture", json!({ "text": "x" })));
    let before = history(&vault);
    let own = format!("http://{}", server.addr);
    for origin in [
        "https://evil.example",
        "null",
        "http://localhost:3000",
        &own,
    ] {
        let reply = server.send(with(capture.clone(), "Origin", origin)).await;
        assert_eq!(reply.status, 403, "{origin}: {}", reply.body);
    }
    for host in ["evil.example", "evil.example:8742", "192.168.1.20"] {
        let reply = server.send(with(capture.clone(), "Host", host)).await;
        assert_eq!(reply.status, 403, "{host}: {}", reply.body);
    }
    assert_eq!(history(&vault), before);

    let by_name = format!("localhost:{}", server.addr.port());
    let reply = server.send(with(capture, "Host", &by_name)).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
}

#[tokio::test]
async fn an_allowed_host_name_is_answered_and_still_needs_the_token() {
    let vault = Vault::new();
    let options = HttpOptions {
        allow_hosts: vec!["host.docker.internal".parse().unwrap()],
        ..HttpOptions::default()
    };
    let server = start_with(&vault, options).await;
    let status = server.post(tool_call("fjord_status", json!({})));
    let named = |host: &str| with(status.clone(), "Host", host);
    let with_port = format!("host.docker.internal:{}", server.addr.port());
    for host in [
        &with_port,
        "host.docker.internal",
        "HOST.Docker.Internal:1",
        "localhost",
        &server.addr.to_string(),
    ] {
        assert_eq!(server.send(named(host)).await.status, 200, "{host}");
    }
    for host in [
        "evil.example",
        "docker.internal",
        "host.docker.internal.evil.example",
        "evil.host.docker.internal",
    ] {
        assert_eq!(server.send(named(host)).await.status, 403, "{host}");
    }
    let unsigned = without(named(&with_port), "Authorization");
    assert_eq!(server.send(unsigned).await.status, 401);
    let page = with(named(&with_port), "Origin", "https://evil.example");
    assert_eq!(server.send(page).await.status, 403);

    // Without the option the same name is refused.
    // (Another vault, kept alive: its folder holds the token.)
    let other = Vault::new();
    let plain = start(&other).await;
    let request = plain.post(tool_call("fjord_status", json!({})));
    let refused = with(request, "Host", "host.docker.internal");
    assert_eq!(plain.send(refused).await.status, 403);
}

#[tokio::test]
async fn only_posts_to_the_mcp_path_are_served() {
    let vault = Vault::new();
    let server = start(&vault).await;
    for path in [
        "/",
        "/mcp/",
        "/mcp/x",
        "/.well-known/oauth-protected-resource",
    ] {
        let mut request = without(server.post(json!({})), "Authorization");
        request.path = path.into();
        assert_eq!(server.send(request).await.status, 404, "{path}");
    }
    for method in ["GET", "DELETE", "PUT"] {
        let mut request = server.post(json!({}));
        request.method = method;
        assert_eq!(server.send(request).await.status, 405, "{method}");
    }
}

#[tokio::test]
async fn a_capture_far_over_the_default_request_limit_arrives() {
    let vault = Vault::new();
    let server = start(&vault).await;
    // The library's own limit is 4 MiB; the vault's file limit is 25 MB.
    let text = "fjord ".repeat(1_000_000);
    let captured = server.call("fjord_capture", json!({ "text": text })).await;
    let path = captured["structuredContent"]["path"].as_str().unwrap();
    assert_eq!(vault.text(path).len(), text.len());
}

#[tokio::test]
async fn requests_at_the_same_time_all_succeed() {
    let vault = Vault::new();
    let server = std::sync::Arc::new(start(&vault).await);
    let before = vault.subjects().len();
    let calls: Vec<_> = (0..8)
        .map(|n| {
            let server = server.clone();
            tokio::spawn(async move {
                server
                    .call("fjord_capture", json!({ "text": format!("note {n}") }))
                    .await
            })
        })
        .collect();
    let mut paths = std::collections::BTreeSet::new();
    for call in calls {
        let result = call.await.unwrap();
        assert_ne!(result["isError"], true, "{result}");
        paths.insert(
            result["structuredContent"]["path"]
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    assert_eq!(paths.len(), 8);
    assert_eq!(vault.subjects().len(), before + 8);
    assert!(vault.uncommitted().is_empty());
}

#[tokio::test]
async fn stopping_finishes_the_requests_in_progress() {
    let vault = Vault::new();
    let server = start(&vault).await;
    // Hold the vault so a capture is still waiting when the server stops.
    let held = VaultLock::acquire(vault.root(), Duration::ZERO).unwrap();
    let request = server.post(tool_call("fjord_capture", json!({ "text": "last" })));
    let addr = server.addr;
    let waiting = tokio::spawn(send(addr, request));
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!waiting.is_finished() && !server.stopped.is_finished());
    assert!(
        TcpStream::connect(addr).await.is_err(),
        "no new connections"
    );
    drop(held);

    let reply = waiting.await.unwrap();
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_ne!(reply.json()["result"]["isError"], true, "{}", reply.body);
    server.stopped.await.unwrap();
    assert!(vault.uncommitted().is_empty());
}

#[tokio::test]
async fn a_slow_write_still_gets_its_reply_when_the_server_stops() {
    let vault = Vault::new();
    let lock_wait = Duration::from_secs(8);
    let server = start_waiting(&vault, HttpOptions::default(), lock_wait).await;
    // Another writer has the vault, then another program has Git's index:
    // each within the wait, together well beyond it.
    let held = VaultLock::acquire(vault.root(), Duration::ZERO).unwrap();
    let index = vault.root().join(".git/index.lock");
    fs::write(&index, "").unwrap();
    let request = server.post(tool_call("fjord_capture", json!({ "text": "slow" })));
    let waiting = tokio::spawn(send(server.addr, request));
    tokio::time::sleep(Duration::from_millis(200)).await;
    server.stop.send(()).unwrap();

    tokio::time::sleep(Duration::from_millis(5_300)).await;
    drop(held);
    tokio::time::sleep(Duration::from_millis(5_500)).await;
    assert!(!waiting.is_finished(), "still waiting for Git");
    // A process ends when `run` returns, and the reply with it.
    assert!(!server.stopped.is_finished(), "gave up on the request");
    fs::remove_file(index).unwrap();

    let reply = waiting.await.unwrap();
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_ne!(reply.json()["result"]["isError"], true, "{}", reply.body);
    server.stopped.await.unwrap();
    assert!(vault.uncommitted().is_empty());
}

#[tokio::test]
async fn idle_connections_do_not_delay_stopping() {
    let vault = Vault::new();
    let server = start(&vault).await;
    // One connection that has finished a request and is kept open, and one
    // that has sent nothing.
    let mut used = TcpStream::connect(server.addr).await.unwrap();
    let host = server.addr;
    let request = format!("GET /other HTTP/1.1\r\nHost: {host}\r\n\r\n");
    used.write_all(request.as_bytes()).await.unwrap();
    let mut answer = [0; 512];
    let read = used.read(&mut answer).await.unwrap();
    assert!(answer[..read].starts_with(b"HTTP/1.1 404"));
    let _silent = TcpStream::connect(server.addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    server.stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(3), server.stopped)
        .await
        .expect("stopped at once")
        .unwrap();
}
