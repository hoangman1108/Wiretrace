//! The mb-devtools event contract.
//!
//! One session is one JS runtime launch of one app. It is stored as
//! `.devtools/sessions/<sessionId>.jsonl`: line 1 is an [`Event`] whose kind is
//! [`EventKind::Session`], every later line is one [`Event`] in `seq` order.
//!
//! The TypeScript mirror in `packages/client/src/schema.gen.ts` is generated
//! from these types by the `ts_bindings_are_in_sync` test.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Bumped only for a breaking change. Within a version fields are only added.
pub const SCHEMA_VERSION: u8 = 1;

/// Replaces every sensitive value the client redacts.
pub const REDACTED: &str = "[redacted]";

/// `YYYYMMDD-HHMMSS-<4 chars>` in device local time, so sessions sort by start.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct SessionId(pub String);

/// `<sessionId>.<seq>`, unique across sessions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub struct EventId(pub String);

/// `<sessionId>.ws<n>`, shared by every event of one socket.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub struct SocketId(pub String);

/// One line of a session file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Event {
    #[serde(flatten)]
    pub base: EventBase,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// Fields every line carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EventBase {
    /// Schema version, `1`.
    #[ts(type = "1")]
    pub v: u8,
    pub id: EventId,
    pub session_id: SessionId,
    /// Monotonic per session, `0` for the session line. Assigned by the client.
    pub seq: u64,
    /// Epoch ms on the device clock when it happened (for `http`: request start).
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum EventKind {
    #[serde(rename = "session")]
    Session(SessionInfo),
    #[serde(rename = "http")]
    Http(HttpExchange),
    #[serde(rename = "ws.connect")]
    WsConnect(WsConnect),
    #[serde(rename = "ws.open")]
    WsOpen(WsRef),
    #[serde(rename = "ws.frame")]
    WsFrame(WsFrame),
    #[serde(rename = "ws.close")]
    WsClose(WsClose),
    #[serde(rename = "ws.error")]
    WsError(WsError),
    #[serde(rename = "log")]
    Log(LogEntry),
    #[serde(rename = "error")]
    Error(ErrorReport),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Ios,
    Android,
    Web,
}

/// Line 1 of every session file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    /// Short app id: `mobile-nitro`, `mobile`, `www`.
    pub app: String,
    pub platform: Platform,
    pub device: DeviceInfo,
    pub build: BuildInfo,
    pub sdk_version: String,
    /// Set by the hub when it writes line 1, ignored when sent by a client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hub: Option<HubStamp>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields)]
pub struct DeviceInfo {
    /// `iPhone16,1`, `Pixel 8`, or the browser user agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulator: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields)]
pub struct BuildInfo {
    /// Marketing version, `3.12.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Native build number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_number: Option<String>,
    /// Whatever identifies the running JS: bundle hash, OTA update id or git commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// `development`, `staging`, `production`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HubStamp {
    pub received_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote_address: Option<String>,
}

/// Lower-cased header names. Sensitive values are [`REDACTED`].
pub type Headers = BTreeMap<String, String>;

/// A captured payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Body {
    /// UTF-8 byte size before truncation.
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub content_type: Option<String>,
    #[serde(flatten)]
    pub content: BodyContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BodyContent {
    /// Complete JSON, parsed and redacted, so it can be queried by field.
    Json {
        #[ts(type = "unknown")]
        json: serde_json::Value,
    },
    /// Non-JSON text, or JSON cut at the size limit (`truncated: true`).
    Text { text: String, truncated: bool },
    /// `ArrayBuffer`, `Blob`, `FormData`: only the size is kept.
    Binary,
}

/// One request, written when it finishes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HttpExchange {
    pub method: String,
    /// Sensitive query params are [`REDACTED`].
    pub url: String,
    pub request: HttpRequest,
    #[serde(flatten)]
    pub outcome: HttpOutcome,
    /// From `ts` to the response body being read, or to the failure.
    pub duration_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct HttpRequest {
    pub headers: Headers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<Body>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum HttpOutcome {
    Response(HttpResponse),
    /// No response: network error, abort or timeout.
    Error(FailureInfo),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HttpResponse {
    pub status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status_text: Option<String>,
    pub headers: Headers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<Body>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FailureInfo {
    /// `TypeError`, `AbortError`, `TimeoutError`.
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WsRef {
    pub socket_id: SocketId,
    pub url: String,
}

/// The app constructed a socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WsConnect {
    #[serde(flatten)]
    pub socket: WsRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub protocols: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    In,
    Out,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WsFrame {
    #[serde(flatten)]
    pub socket: WsRef,
    pub dir: Direction,
    pub data: Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum CloseInitiator {
    /// The app called `close()`.
    Client,
    /// The server or the network closed it.
    Remote,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WsClose {
    #[serde(flatten)]
    pub socket: WsRef,
    pub initiator: CloseInitiator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub was_clean: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WsError {
    #[serde(flatten)]
    pub socket: WsRef,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Log,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LogEntry {
    pub level: LogLevel,
    /// The console arguments formatted into one line, truncated.
    pub message: String,
    /// Raw arguments, serialized and redacted, when any was not a string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown[]")]
    pub args: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum ErrorSource {
    /// The global uncaught exception handler.
    Global,
    /// An unhandled promise rejection.
    Promise,
    /// `devtools.reportError()`.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ErrorReport {
    pub name: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stack: Option<String>,
    pub source: ErrorSource,
    pub fatal: bool,
}

/// Client to hub over `ws://<hub>:8099/ingest`, one JSON text frame each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ClientMessage {
    /// First frame on every (re)connect. `session` must be the session line.
    Hello { session: Box<Event> },
    /// Events in seq order. The hub drops any seq it already stored.
    Events { events: Vec<Event> },
}

/// Hub to client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum HubMessage {
    /// Reply to hello: the highest seq stored for the session. `0` means only the
    /// session line, which the hub writes on the first hello.
    Welcome {
        #[serde(rename = "lastSeq")]
        last_seq: u64,
    },
}
