//! MCP server on stdio with `list_sessions`, `query_events` and `get_event`.

use anyhow::{Context, Result};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::query::{self, Filter};
use crate::store::{self, DataDir};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 500;

#[derive(Debug, Clone)]
pub struct DevtoolsMcp {
    dir: DataDir,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListSessionsParams {
    /// Most recent sessions to return (default 20).
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryEventsParams {
    /// Session id from `list_sessions`. Default: the most recently written session.
    pub session: Option<String>,
    /// Comma-separated event types: session, http, ws.connect, ws.open, ws.frame, ws.close,
    /// ws.error, log, error. `ws` matches every ws.* type.
    #[serde(rename = "type")]
    pub types: Option<String>,
    /// HTTP status filter, keeps only http events: `500`, `4xx`, `>=400`, `<300`, `!=200`,
    /// `error` (failed without a response). Comma means OR, e.g. `5xx,error`.
    pub status: Option<String>,
    /// Case-insensitive substring of the request or socket URL.
    pub url: Option<String>,
    /// HTTP method, e.g. POST.
    pub method: Option<String>,
    /// Minimum log level (debug, log, info, warn, error); keeps only log events.
    pub level: Option<String>,
    /// Exact socketId, to follow one WebSocket.
    pub socket: Option<String>,
    /// Case-insensitive substring anywhere in the event JSON, bodies included.
    pub text: Option<String>,
    /// Only events after this seq, to poll for new events.
    pub after_seq: Option<u64>,
    /// Return the last N matching events (default 50, max 500).
    pub limit: Option<usize>,
    /// Return full events with headers and bodies instead of one-line summaries (default false).
    pub full: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetEventParams {
    /// Event id `<sessionId>.<seq>`, as returned by `query_events`.
    pub id: String,
}

fn ok_json(value: &Value) -> CallToolResult {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    CallToolResult::success(vec![ContentBlock::text(text)])
}

fn tool_error(error: &anyhow::Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))])
}

#[tool_router]
impl DevtoolsMcp {
    #[tool(
        description = "List captured app sessions (one per app launch), most recent first: id, \
                       name the user gave it (or null), app, platform, device, version, event \
                       count."
    )]
    async fn list_sessions(
        &self,
        Parameters(params): Parameters<ListSessionsParams>,
    ) -> CallToolResult {
        match store::list_sessions(&self.dir).await {
            Ok(mut sessions) => {
                sessions.truncate(params.limit.unwrap_or(20));
                ok_json(&json!(sessions))
            }
            Err(error) => tool_error(&error),
        }
    }

    #[tool(
        description = "Query captured events of one session (HTTP requests, WebSocket frames, \
                       console logs, JS errors). Returns one-line summaries with ids; pass \
                       full=true or call get_event for headers and bodies."
    )]
    async fn query_events(
        &self,
        Parameters(params): Parameters<QueryEventsParams>,
    ) -> CallToolResult {
        match self.query(params).await {
            Ok(value) => ok_json(&value),
            Err(error) => tool_error(&error),
        }
    }

    #[tool(description = "Get one full event by id, with redacted headers and bodies.")]
    async fn get_event(&self, Parameters(params): Parameters<GetEventParams>) -> CallToolResult {
        match store::get_event(&self.dir, &params.id).await {
            Ok(event) => ok_json(&event),
            Err(error) => tool_error(&error),
        }
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "the rmcp tool_handler macro generates async trait methods without awaits"
)]
#[tool_handler]
impl ServerHandler for DevtoolsMcp {}

impl DevtoolsMcp {
    #[must_use]
    pub fn new(dir: DataDir) -> Self {
        Self { dir }
    }

    /// The `query_events` result as JSON.
    ///
    /// # Errors
    /// Fails on an unknown session or an invalid filter.
    pub async fn query(&self, params: QueryEventsParams) -> Result<Value> {
        let session = match params.session {
            Some(session) => session,
            None => store::latest_session(&self.dir).await?,
        };
        let filter = Filter {
            types: params.types,
            status: params.status,
            url: params.url,
            method: params.method,
            level: params.level,
            socket: params.socket,
            text: params.text,
            after_seq: params.after_seq,
        }
        .compile()?;
        let events = store::read_session(&self.dir, &session).await?;
        let last_seq = events.last().and_then(|event| event.get("seq")).cloned();
        let limit = params.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
        let matched = filter.apply(events, limit);
        let events = if params.full.unwrap_or(false) {
            matched
        } else {
            let mut rows = Vec::with_capacity(matched.len());
            for event in &matched {
                rows.push(json!({
                    "id": event.get("id"),
                    "ts": event.get("ts"),
                    "type": event.get("type"),
                    "summary": query::clip(&query::summary(event), 300),
                }));
            }
            rows
        };
        Ok(json!({ "session": session, "lastSeq": last_seq, "events": events }))
    }
}

/// Serves MCP on stdin/stdout until the client disconnects.
///
/// # Errors
/// Fails when the transport breaks.
pub async fn run(dir: DataDir) -> Result<()> {
    let service = DevtoolsMcp::new(dir)
        .serve(rmcp::transport::stdio())
        .await
        .context("start MCP server")?;
    service.waiting().await.context("MCP server")?;
    Ok(())
}
