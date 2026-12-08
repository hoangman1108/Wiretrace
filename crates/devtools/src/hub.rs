//! The hub: WebSocket ingest from apps, JSONL storage, the web UI and its live feed.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use mb_devtools_schema::{Event, HubMessage};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast};

use crate::store::{self, DataDir, SessionWriter};

pub const DEFAULT_PORT: u16 = 8099;
pub const BONJOUR_TYPE: &str = "_mbdevtools._tcp.local.";
const UI_HTML: &str = include_str!("ui.html");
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
    writers: Mutex<HashMap<String, SharedWriter>>,
    /// JSON messages for web UI clients.
    live: broadcast::Sender<String>,
}

impl HubState {
    #[must_use]
    pub fn new(dir: DataDir) -> Arc<Self> {
        let (live, _) = broadcast::channel(1024);
        Arc::new(Self {
            dir,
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

    fn publish(&self, message: &Value) {
        // No receivers just means no web UI is open.
        let _ = self.live.send(message.to_string());
    }
}

pub fn router(state: Arc<HubState>) -> Router {
    Router::new()
        .route("/", get(|| async { Html(UI_HTML) }))
        .route("/ingest", get(ingest))
        .route("/live", get(live))
        .route("/api/sessions", get(api_sessions))
        .route("/api/sessions/{id}/events", get(api_session_events))
        .route("/api/events/{id}", get(api_event))
        .with_state(state)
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
    tracing::info!("web UI: http://localhost:{port}");
    for ip in lan_addresses() {
        tracing::info!("apps on the LAN: ws://{ip}:{port}/ingest  (UI http://{ip}:{port})");
    }
    let _bonjour = if options.bonjour {
        advertise(port)
    } else {
        None
    };
    serve(listener, HubState::new(options.dir)).await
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
            &format!("mb-devtools on {host}"),
            &format!("{host}.local."),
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

/// `mb_devtools_schema::ClientMessage` with events kept as raw JSON, so the hub stores event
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

async fn api_sessions(State(state): State<Arc<HubState>>) -> Result<Response, ApiError> {
    let sessions = store::list_sessions(&state.dir)
        .await
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}")))?;
    Ok(axum::Json(sessions).into_response())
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

async fn api_event(
    State(state): State<Arc<HubState>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let event = store::get_event(&state.dir, &id)
        .await
        .map_err(|e| not_found(&e))?;
    Ok(axum::Json(event).into_response())
}
