//! The Streamable HTTP transport (`SPEC.md` §8.5, §13.4).
//!
//! A client authenticates with a bearer token, which alone decides its
//! preset. The server keeps no sessions: every request is checked and
//! answered on its own. It speaks plain HTTP, so listening beyond loopback
//! must be asked for, and then belongs behind a TLS proxy or a private
//! network.

use std::{
    convert::Infallible,
    fmt,
    future::Future,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::pin,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use fjord_core::access::Preset;
use fjord_git::{VaultError, wiki::MOST_WAITS};
use http_body_util::{BodyExt, Full, combinators::BoxBody};
use hyper::{
    HeaderMap, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header,
    server::conn::http1,
    service::service_fn,
};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::graceful::GracefulShutdown,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::net::TcpListener;

use crate::{FjordServer, token::Tokens, tools::Context};

/// The path MCP is served on.
pub const MCP_PATH: &str = "/mcp";

/// Where the server listens when no address is given.
pub const DEFAULT_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8742);

/// How long a client may take to send its request headers, which is also
/// how long an idle connection is kept.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// Time a stopping server allows a request for its own work, beyond its
/// waits for the vault and for Git.
const STOP_SLACK: Duration = Duration::from_secs(30);

/// How long to pause when a connection cannot be accepted.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// Room in a request for everything around a capture's content.
const BODY_SLACK_BYTES: usize = 8 * 1024 * 1024;

type McpService = StreamableHttpService<FjordServer, NeverSessionManager>;
type Body = BoxBody<Bytes, Infallible>;

/// Why the server could not start.
#[derive(Debug)]
pub enum HttpError {
    /// Other machines could reach the address, and that was not asked for.
    NotLoopback(SocketAddr),
    /// The address could not be listened on.
    Bind {
        /// The address asked for.
        addr: SocketAddr,
        /// The underlying error.
        source: io::Error,
    },
    /// The vault could not be read.
    Vault(VaultError),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::NotLoopback(addr) => write!(
                f,
                "{addr} can be reached from other machines. Use a loopback \
                 address such as {DEFAULT_ADDR}, or add --expose."
            ),
            HttpError::Bind { addr, source } => write!(f, "cannot listen on {addr}: {source}"),
            HttpError::Vault(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for HttpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HttpError::NotLoopback(_) => None,
            HttpError::Bind { source, .. } => Some(source),
            HttpError::Vault(e) => Some(e),
        }
    }
}

/// Refuse an address other machines can reach, unless `expose` asks for it.
pub fn check_address(addr: SocketAddr, expose: bool) -> Result<(), HttpError> {
    if addr.ip().is_loopback() || expose {
        Ok(())
    } else {
        Err(HttpError::NotLoopback(addr))
    }
}

/// A name or IP address, without a port, that a client may call a loopback
/// server by, beside the server's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostName(String);

impl FromStr for HostName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bracketed = text.strip_prefix('[').and_then(|t| t.strip_suffix(']'));
        // An IPv6 address is kept in brackets, as a `Host` header has it.
        let name = match bracketed.unwrap_or(text).parse::<Ipv6Addr>() {
            Ok(ip) => Some(format!("[{ip}]")),
            Err(_) => (bracketed.is_none() && is_name(text)).then(|| text.to_ascii_lowercase()),
        };
        name.map(Self).ok_or_else(|| {
            format!(
                "`{text}` is not a host name or IP address; give it without a port, \
                 as in host.docker.internal"
            )
        })
    }
}

/// Letters, digits, `.`, `-` and `_`, with at least one letter or digit.
fn is_name(text: &str) -> bool {
    text.len() <= 253
        && text.bytes().any(|b| b.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// How a server listens.
#[derive(Debug, Clone, Default)]
pub struct HttpOptions {
    /// Let the address be one that other machines can reach.
    pub expose: bool,
    /// More names a loopback server answers to. An exposed server answers to
    /// any name.
    pub allow_hosts: Vec<HostName>,
}

/// An HTTP server listening for one vault.
pub struct HttpServer {
    listener: TcpListener,
    addr: SocketAddr,
    stop_wait: Duration,
    state: Arc<State>,
}

/// What each request is answered from.
struct State {
    tokens: Tokens,
    /// The MCP service for requests holding the owner's token.
    owner: McpService,
}

impl HttpServer {
    /// Listen on `addr` for the vault `context` works on, with the tokens
    /// that vault accepts. The context's preset is not used: each request's
    /// token decides it. An address other machines can reach is refused
    /// unless `options` expose it.
    pub async fn bind(
        context: Context,
        addr: SocketAddr,
        options: &HttpOptions,
    ) -> Result<Self, HttpError> {
        check_address(addr, options.expose)?;
        let vault = context.vault_for_server().map_err(HttpError::Vault)?;
        let bind_error = |source| HttpError::Bind { addr, source };
        let listener = TcpListener::bind(addr).await.map_err(bind_error)?;
        let addr = listener.local_addr().map_err(bind_error)?;

        let max_body = max_body_bytes(vault.manifest.raw.max_file_mb);
        let config = config(addr, &options.allow_hosts, max_body);
        let stop_wait = stop_wait(context.lock_wait());
        let tokens = Tokens::of(context.root());
        // The owner's token is the only way in, and grants only this.
        let context = context.with_preset(Preset::Owner);
        let owner = StreamableHttpService::new(
            move || Ok(FjordServer::with_context(context.clone())),
            Arc::new(NeverSessionManager::default()),
            config,
        );
        Ok(Self {
            listener,
            addr,
            stop_wait,
            state: Arc::new(State { tokens, owner }),
        })
    }

    /// The address listened on, with the port chosen if 0 was asked for.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// The longest [`HttpServer::run`] takes to return once asked to stop,
    /// which it does only while requests are in progress. Whatever stops the
    /// process must allow it this long.
    pub fn stop_wait(&self) -> Duration {
        self.stop_wait
    }

    /// The URL clients connect to.
    pub fn url(&self) -> String {
        format!("http://{}{MCP_PATH}", self.addr)
    }

    /// Answer requests until `shutdown` resolves, then take no more and wait
    /// up to [`HttpServer::stop_wait`] to answer those in progress.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        let connections = GracefulShutdown::new();
        let mut shutdown = pin!(shutdown);
        loop {
            let accepted = tokio::select! {
                accepted = self.listener.accept() => accepted,
                () = &mut shutdown => break,
            };
            let Ok((stream, _)) = accepted else {
                // Out of file descriptors, say: wait rather than spin.
                tokio::time::sleep(ACCEPT_PAUSE).await;
                continue;
            };
            let state = self.state.clone();
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |request| respond(state.clone(), request)),
                );
            let connection = connections.watch(connection);
            tokio::spawn(async move {
                // A client that breaks off concerns only itself.
                let _ = connection.await;
            });
        }
        drop(self.listener);
        tokio::select! {
            () = connections.shutdown() => {}
            () = tokio::time::sleep(self.stop_wait) => {}
        }
    }
}

/// How long a stopping server waits for requests in progress: as long as a
/// write may, when each of its waits may take `lock_wait`. A service manager
/// must allow the process this long before killing it.
pub fn stop_wait(lock_wait: Duration) -> Duration {
    lock_wait
        .saturating_mul(MOST_WAITS)
        .saturating_add(STOP_SLACK)
}

/// How rmcp checks and answers the requests that get past authentication.
fn config(
    addr: SocketAddr,
    allow_hosts: &[HostName],
    max_body_bytes: usize,
) -> StreamableHttpServerConfig {
    let mut config = StreamableHttpServerConfig::default()
        // Fjord serves no web page and answers no cross-origin check, so a
        // request from a page in a browser has no business here.
        .enforce_origin_validation()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(max_body_bytes);
    if addr.ip().is_loopback() {
        // Only requests addressed to this machine by a loopback name or one
        // the owner allowed, so a web site cannot point its own name here
        // (DNS rebinding). The list is never empty, which would allow all.
        config.allowed_hosts.push(addr.ip().to_string());
        config
            .allowed_hosts
            .extend(allow_hosts.iter().map(|host| host.0.clone()));
    } else {
        // Reached by whatever name or address the network gives it.
        config = config.disable_allowed_hosts();
    }
    config
}

/// The largest request accepted: a capture of the vault's largest file in
/// base64, and the rest of the call.
fn max_body_bytes(max_file_mb: u32) -> usize {
    let file = (max_file_mb as usize).saturating_mul(1024 * 1024);
    file.div_ceil(3)
        .saturating_mul(4)
        .saturating_add(BODY_SLACK_BYTES)
}

/// Answer one request.
async fn respond(
    state: Arc<State>,
    mut request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    if request.uri().path() != MCP_PATH {
        let text = "Not found. MCP is served at /mcp.";
        return Ok(plain(StatusCode::NOT_FOUND, text));
    }
    // Before anything else, the body included, is looked at.
    if authenticate(&state.tokens, request.headers()) != Some(Preset::Owner) {
        let mut response = plain(StatusCode::UNAUTHORIZED, "Unauthorized");
        let challenge = header::HeaderValue::from_static("Bearer realm=\"fjord\"");
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge);
        return Ok(response);
    }
    // Nothing past this point needs the token, so nothing there sees it.
    request.headers_mut().remove(header::AUTHORIZATION);
    Ok(state.owner.handle(request).await)
}

/// The preset the request's bearer token grants. The request must carry
/// exactly one `Authorization` header, of the form `Bearer <token>`.
fn authenticate(tokens: &Tokens, headers: &HeaderMap) -> Option<Preset> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return None;
    };
    let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    tokens.preset_for(token.trim())
}

fn plain(status: StatusCode, text: &'static str) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from_static(text.as_bytes())).boxed());
    *response.status_mut() = status;
    response
}

/// Resolves when the process is asked to stop: Ctrl-C, or the signal a
/// service manager sends. Listening starts with this call, not when the
/// result is first awaited.
#[cfg(unix)]
pub fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// Resolves when the process is asked to stop with Ctrl-C.
#[cfg(not(unix))]
pub fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_is_allowed_without_asking() {
        for addr in ["127.0.0.1:8742", "127.1.2.3:1", "[::1]:8742"] {
            assert!(
                check_address(addr.parse().unwrap(), false).is_ok(),
                "{addr}"
            );
        }
        for addr in [
            "0.0.0.0:8742",
            "[::]:8742",
            "192.168.1.20:8742",
            "100.64.0.1:8742",
            "[::ffff:127.0.0.1]:8742",
        ] {
            let parsed = addr.parse().unwrap();
            let err = check_address(parsed, false).unwrap_err();
            assert!(err.to_string().contains("--expose"), "{err}");
            assert!(check_address(parsed, true).is_ok(), "{addr}");
        }
    }

    #[test]
    fn the_host_is_checked_on_loopback_only() {
        let extra = ["host.docker.internal".parse().unwrap()];
        let loopback = config("127.0.0.2:1".parse().unwrap(), &extra, 1);
        assert_eq!(
            loopback.allowed_hosts,
            [
                "localhost",
                "127.0.0.1",
                "::1",
                "127.0.0.2",
                "host.docker.internal"
            ]
        );
        assert!(loopback.allowed_origins.is_empty());
        let exposed = config("0.0.0.0:1".parse().unwrap(), &extra, 1);
        assert!(exposed.allowed_hosts.is_empty());
    }

    #[test]
    fn host_names_are_bare_names_or_addresses() {
        for (given, kept) in [
            ("host.docker.internal", "host.docker.internal"),
            ("My-Mac.local.", "my-mac.local."),
            ("fjord_box", "fjord_box"),
            ("172.17.0.1", "172.17.0.1"),
            ("fd00::1", "[fd00::1]"),
            ("[FD00::1]", "[fd00::1]"),
        ] {
            assert_eq!(given.parse(), Ok(HostName(kept.into())), "{given}");
        }
        let long = "a".repeat(254);
        for bad in [
            "",
            " ",
            ".",
            "*",
            "*.docker.internal",
            "host.docker.internal:8742",
            "http://host.docker.internal",
            "host/mcp",
            "user@host",
            "two words",
            "host\n",
            "[host]",
            "[fd00::1]:8742",
            "[172.17.0.1]",
            "bücher.example",
            &long,
        ] {
            let err = bad.parse::<HostName>().unwrap_err();
            assert!(err.contains("without a port"), "{bad}: {err}");
        }
    }

    #[test]
    fn stopping_allows_for_every_wait_a_write_may_make() {
        let default = stop_wait(fjord_git::DEFAULT_WAIT);
        assert_eq!(default, Duration::from_secs(4 * 10 + 30));
        assert_eq!(stop_wait(Duration::ZERO), STOP_SLACK);
        assert_eq!(stop_wait(Duration::MAX), Duration::MAX);
    }

    #[test]
    fn a_request_may_hold_the_largest_capture() {
        let max = max_body_bytes(25);
        assert!(max > 25 * 1024 * 1024 * 4 / 3, "{max}");
        assert!(max < 64 * 1024 * 1024, "{max}");
    }
}
