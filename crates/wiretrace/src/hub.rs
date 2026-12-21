//! The hub: WebSocket ingest from apps, JSONL storage, the web UI and its live feed.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast};
use wiretrace_schema::{Event, HubMessage};

use crate::store::{self, DataDir, SessionSummary, SessionWriter};

pub const DEFAULT_PORT: u16 = 8099;
pub const BONJOUR_TYPE: &str = "_wiretrace._tcp.local.";
const UI_HTML: &str = include_str!("ui.html");
/// Sixteen 40x30 frames side by side: asleep (2), blinking, awake with the tail up, halfway and
/// down, running (6), lost (2) and startled (2).
const CAT_PNG: &[u8] = include_bytes!("cat.png");
const LOGO_SVG: &str = include_str!("../../../docs/images/logo.svg");
const DEFAULT_EVENT_LIMIT: usize = 5000;

#[derive(Debug, Clone)]
pub struct HubOptions {
    pub host: IpAddr,
    pub port: u16,
    pub dir: DataDir,
    pub bonjour: bool,
}

type SharedWriter = Arc<Mutex<SessionWriter>>;

pub struct HubState {
    dir: DataDir,
    /// Required on read routes from non-loopback peers.
    token: String,
    writers: Mutex<HashMap<String, SharedWriter>>,
    /// JSON messages for web UI clients.
    live: broadcast::Sender<String>,
}

impl HubState {
    #[must_use]
    pub fn new(dir: DataDir, token: String) -> Arc<Self> {
        let (live, _) = broadcast::channel(1024);
        Arc::new(Self {
            dir,
            token,
            writers: Mutex::new(HashMap::new()),
            live,
        })
    }

    async fn writer_for(&self, session: Event, remote: Option<String>) -> Result<SharedWriter> {
        let id = session.base.session_id.0.clone();
        let mut writers = self.writers.lock().await;
        if let Some(writer) = writers.get(&id) {
            return Ok(Arc::clone(writer));
        }
        let writer = Arc::new(Mutex::new(
            SessionWriter::open(&self.dir, session, remote).await?,
        ));
        writers.insert(id, Arc::clone(&writer));
        Ok(writer)
    }

    /// Sessions an app is connected to right now. The map holds one reference to each
    /// writer; every open ingest connection holds another.
    async fn connected(&self) -> HashSet<String> {
        let writers = self.writers.lock().await;
        let mut ids = HashSet::new();
        for (id, writer) in writers.iter() {
            if Arc::strong_count(writer) > 1 {
                ids.insert(id.clone());
            }
        }
        ids
    }

    fn publish(&self, message: &Value) {
        // No receivers just means no web UI is open.
        let _ = self.live.send(message.to_string());
    }
}

/// `/ingest` is open to any peer: apps on the LAN only add events. Every route
/// that reads events goes through [`read_guard`].
pub fn router(state: Arc<HubState>) -> Router {
    Router::new()
        .route("/", get(|| async { Html(UI_HTML) }))
        .route(
            "/cat.png",
            get(|| async { ([(header::CONTENT_TYPE, "image/png")], CAT_PNG) }),
        )
        .route(
            "/logo.svg",
            get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], LOGO_SVG) }),
        )
        .route("/live", get(live))
        .route("/api/version", get(api_version))
        .route("/api/sessions", get(api_sessions))
        .route(
            "/api/sessions/{id}",
            delete(api_delete_session).patch(api_rename_session),
        )
        .route("/api/sessions/{id}/events", get(api_session_events))
        .route("/api/events/{id}", get(api_event))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            read_guard,
        ))
        .route("/ingest", get(ingest))
        .with_state(state)
}

async fn read_guard(
    State(state): State<Arc<HubState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    match authorize_read(
        peer.ip(),
        request.headers(),
        request.uri().query(),
        &state.token,
    ) {
        Ok(()) => next.run(request).await,
        Err((status, message)) => (status, message).into_response(),
    }
}

/// Reads are allowed from loopback addressed as localhost (a DNS-rebound name
/// does not count), or from anywhere with the hub's token, and never from a
/// page of another origin (which could otherwise open `/live`).
///
/// # Errors
/// Returns the status and message to answer with.
pub fn authorize_read(
    peer: IpAddr,
    headers: &HeaderMap,
    query: Option<&str>,
    token: &str,
) -> Result<(), (StatusCode, &'static str)> {
    if !is_same_origin(headers) {
        return Err((StatusCode::FORBIDDEN, "cross-origin request refused"));
    }
    let local = peer.to_canonical().is_loopback() && host_is_loopback(headers);
    if local || query_has_token(query, token) {
        return Ok(());
    }
    Err((
        StatusCode::UNAUTHORIZED,
        "add ?token=<token>: open the UI link `wiretrace hub` printed for this address",
    ))
}

fn is_same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let origin_host = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"));
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    match (origin_host, host) {
        (Some((_, origin_host)), Some(host)) => origin_host.eq_ignore_ascii_case(host),
        (None, _) | (_, None) => false,
    }
}

fn host_is_loopback(headers: &HeaderMap) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
    else {
        return false;
    };
    let name = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

fn query_has_token(query: Option<&str>, token: &str) -> bool {
    let Some(query) = query else { return false };
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("token=") {
            return constant_time_eq(value.as_bytes(), token.as_bytes());
        }
    }
    false
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 128 random bits as hex, new on every hub start.
///
/// # Errors
/// Fails when the OS random source is unavailable.
pub fn new_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("read OS randomness: {error}"))?;
    let mut token = String::with_capacity(32);
    for byte in bytes {
        let _ = write!(token, "{byte:02x}");
    }
    Ok(token)
}

/// Serves on `listener` until ctrl-c.
///
/// # Errors
/// Fails when the server stops on an I/O error.
pub async fn serve(listener: TcpListener, state: Arc<HubState>) -> Result<()> {
    let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("hub server stopped")
}

/// Binds, logs where to reach the hub, advertises it over Bonjour and serves.
///
/// # Errors
/// Fails when the port cannot be bound.
pub async fn run(options: HubOptions) -> Result<()> {
    let address = SocketAddr::new(options.host, options.port);
    let listener = TcpListener::bind(address).await.with_context(|| {
        format!("bind {address}: is another hub running? pick another port with --port")
    })?;
    let port = listener.local_addr().context("read bound address")?.port();
    tracing::info!(dir = %options.dir.sessions().display(), "writing sessions");
    let token = new_token()?;
    tracing::info!("web UI: http://localhost:{port}");
    for ip in lan_addresses() {
        tracing::info!("apps connect to ws://{ip}:{port}/ingest");
        tracing::info!("UI from another machine: http://{ip}:{port}/?token={token}");
    }
    let _bonjour = if options.bonjour {
        advertise(port)
    } else {
        None
    };
    serve(listener, HubState::new(options.dir, token)).await
}

fn lan_addresses() -> Vec<IpAddr> {
    let mut addresses = Vec::new();
    for interface in if_addrs::get_if_addrs().unwrap_or_default() {
        let ip = interface.ip();
        if ip.is_ipv4() && !interface.is_loopback() && !interface.is_link_local() {
            addresses.push(ip);
        }
    }
    addresses
}

/// Keeps the advert alive while the returned daemon lives.
fn advertise(port: u16) -> Option<mdns_sd::ServiceDaemon> {
    let host = hostname::get()
        .ok()?
        .to_string_lossy()
        .trim_end_matches(".local")
        .to_owned();
    let result = mdns_sd::ServiceDaemon::new().and_then(|daemon| {
        let info = mdns_sd::ServiceInfo::new(
            BONJOUR_TYPE,
            &format!("wiretrace on {host}"),
            // Our own host name: announcing the Mac's name makes macOS see a conflict and rename it.
            &format!("wiretrace-{host}.local."),
            (),
            port,
            &[("path", "/ingest")][..],
        )?
        .enable_addr_auto();
        daemon.register(info)?;
        Ok(daemon)
    });
    match result {
        Ok(daemon) => {
            tracing::info!("advertising {BONJOUR_TYPE} on port {port}");
            Some(daemon)
        }
        Err(error) => {
            tracing::warn!(%error, "Bonjour advert failed; apps must use the hub's IP");
            None
        }
    }
}

async fn ingest(
    upgrade: WebSocketUpgrade,
    State(state): State<Arc<HubState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    upgrade.on_upgrade(move |socket| async move {
        if let Err(error) = ingest_loop(socket, &state, peer).await {
            tracing::warn!(%peer, "ingest connection closed: {error:#}");
        }
        // The connection's writer is dropped by now, so the session reads as offline.
        state.publish(&json!({ "t": "sessions" }));
    })
}

async fn ingest_loop(mut socket: WebSocket, state: &HubState, peer: SocketAddr) -> Result<()> {
    let mut writer: Option<SharedWriter> = None;
    while let Some(message) = socket.recv().await {
        let text = match message.context("receive")? {
            Message::Text(text) => text,
            Message::Close(_) => break,
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => continue,
        };
        let message: ClientMessageLoose =
            serde_json::from_str(text.as_str()).context("parse client message")?;
        match message {
            ClientMessageLoose::Hello { session } => {
                let session: Event =
                    serde_json::from_value(session).context("parse hello session")?;
                let id = session.base.session_id.0.clone();
                let opened = state
                    .writer_for(session, Some(peer.ip().to_string()))
                    .await?;
                let last_seq = opened.lock().await.last_seq();
                let reply = HubMessage::Welcome { last_seq };
                socket
                    .send(Message::Text(serde_json::to_string(&reply)?.into()))
                    .await?;
                tracing::info!(session = %id, %peer, last_seq, "app connected");
                state.publish(&json!({ "t": "session", "sessionId": id }));
                writer = Some(opened);
            }
            ClientMessageLoose::Events { events } => {
                let Some(writer) = &writer else {
                    bail!("events before hello");
                };
                let mut writer = writer.lock().await;
                let written = writer.append(events).await?;
                if !written.is_empty() {
                    state.publish(&json!({ "t": "events", "events": written }));
                }
            }
        }
    }
    Ok(())
}

/// `wiretrace_schema::ClientMessage` with events kept as raw JSON, so the hub stores event
/// types newer than this build.
#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum ClientMessageLoose {
    Hello { session: Value },
    Events { events: Vec<Value> },
}

async fn live(upgrade: WebSocketUpgrade, State(state): State<Arc<HubState>>) -> Response {
    upgrade.on_upgrade(move |socket| live_loop(socket, state))
}

async fn live_loop(mut socket: WebSocket, state: Arc<HubState>) {
    let mut feed = state.live.subscribe();
    loop {
        tokio::select! {
            message = feed.recv() => {
                let text = match message {
                    Ok(text) => text,
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        json!({ "t": "lagged", "missed": missed }).to_string()
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => {
                if incoming.is_none_or(|message| message.is_err()) {
                    break;
                }
            }
        }
    }
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

fn not_found(error: &anyhow::Error) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("{error:#}"))
}

/// A session as the hub sees it: the stored summary, and whether its app is connected.
#[derive(Debug, Serialize)]
struct HubSession {
    #[serde(flatten)]
    summary: SessionSummary,
    live: bool,
}

async fn api_version() -> Response {
    axum::Json(json!({ "version": env!("CARGO_PKG_VERSION") })).into_response()
}

async fn api_sessions(State(state): State<Arc<HubState>>) -> Result<Response, ApiError> {
    let sessions = store::list_sessions(&state.dir)
        .await
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}")))?;
    let connected = state.connected().await;
    let sessions: Vec<HubSession> = sessions
        .into_iter()
        .map(|summary| HubSession {
            live: connected.contains(&summary.id),
            summary,
        })
        .collect();
    Ok(axum::Json(sessions).into_response())
}

#[derive(Debug, Deserialize)]
struct RenameBody {
    /// A blank or missing name clears the session's name.
    name: Option<String>,
}

/// `PATCH /api/sessions/{id}` with `{"name": "..."}`.
async fn api_rename_session(
    State(state): State<Arc<HubState>>,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<RenameBody>,
) -> Result<Response, ApiError> {
    let name = body.name.unwrap_or_default();
    store::normalize_name(&name)
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, format!("{error:#}")))?;
    let name = store::rename_session(&state.dir, &id, &name)
        .await
        .map_err(|e| not_found(&e))?;
    state.publish(&json!({ "t": "sessions" }));
    Ok(axum::Json(json!({ "id": id, "name": name })).into_response())
}

#[derive(Debug, Deserialize)]
struct LimitQuery {
    limit: Option<usize>,
}

async fn api_session_events(
    State(state): State<Arc<HubState>>,
    Path(id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Result<Response, ApiError> {
    let mut events = store::read_session(&state.dir, &id)
        .await
        .map_err(|e| not_found(&e))?;
    let skip = events
        .len()
        .saturating_sub(query.limit.unwrap_or(DEFAULT_EVENT_LIMIT));
    let events = events.split_off(skip);
    Ok(axum::Json(events).into_response())
}

/// Deletes a session file, unless an app is still connected to it.
async fn api_delete_session(
    State(state): State<Arc<HubState>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let mut writers = state.writers.lock().await;
    // The map holds one reference; an ingest connection holds the other.
    if writers
        .get(&id)
        .is_some_and(|writer| Arc::strong_count(writer) > 1)
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("session {id} is still connected"),
        ));
    }
    writers.remove(&id);
    store::delete_session(&state.dir, &id)
        .await
        .map_err(|e| not_found(&e))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn api_event(
    State(state): State<Arc<HubState>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let event = store::get_event(&state.dir, &id)
        .await
        .map_err(|e| not_found(&e))?;
    Ok(axum::Json(event).into_response())
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use axum::http::HeaderValue;

    use super::*;

    fn headers(origin: Option<&str>) -> HeaderMap {
        headers_for("192.168.1.5:8099", origin)
    }

    fn headers_for(host: &'static str, origin: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static(host));
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
        }
        headers
    }

    const LAN_PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 23));
    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    #[test]
    fn loopback_reads_without_token() {
        for host in [
            "localhost:8099",
            "127.0.0.1:8099",
            "[::1]:8099",
            "localhost",
        ] {
            assert!(
                authorize_read(LOOPBACK, &headers_for(host, None), None, "s").is_ok(),
                "{host}"
            );
        }
    }

    #[test]
    fn dns_rebound_names_need_the_token() {
        let origin = Some("http://evil.example:8099");
        let rebound = headers_for("evil.example:8099", origin);
        let denied = authorize_read(LOOPBACK, &rebound, None, "secret");
        assert_eq!(denied.unwrap_err().0, StatusCode::UNAUTHORIZED);
        assert!(authorize_read(LOOPBACK, &rebound, Some("token=secret"), "secret").is_ok());
    }

    #[test]
    fn lan_reads_need_the_token() {
        let denied = authorize_read(LAN_PEER, &headers(None), Some("limit=5"), "secret");
        assert_eq!(denied.unwrap_err().0, StatusCode::UNAUTHORIZED);
        let wrong = authorize_read(LAN_PEER, &headers(None), Some("token=nope"), "secret");
        assert!(wrong.is_err());
        let ok = authorize_read(
            LAN_PEER,
            &headers(None),
            Some("limit=5&token=secret"),
            "secret",
        );
        assert!(ok.is_ok());
    }

    #[test]
    fn other_origins_are_refused_even_from_loopback() {
        let local = |origin| headers_for("localhost:8099", Some(origin));
        let evil = authorize_read(LOOPBACK, &local("https://evil.example"), None, "t");
        assert_eq!(evil.unwrap_err().0, StatusCode::FORBIDDEN);
        assert!(authorize_read(LOOPBACK, &local("http://localhost:8099"), None, "t").is_ok());
    }

    #[test]
    fn tokens_are_random_hex() {
        let a = new_token().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, new_token().unwrap());
    }
}
