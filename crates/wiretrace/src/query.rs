//! Event filters and one-line summaries, shared by the CLI, MCP server and web UI API.
//!
//! Filters work on raw JSON so they also apply to lines of event types this build does not know.

use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

/// A filter on HTTP status. Parsed from a comma-separated list where any term may match:
/// `500`, `4xx`, `>=400`, `>400`, `<=299`, `<300`, `!=200`, or `error` (no response).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusFilter(Vec<StatusTerm>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusTerm {
    Exact(u16),
    Class(u16),
    AtLeast(u16),
    AtMost(u16),
    Not(u16),
    NoResponse,
}

impl StatusFilter {
    /// # Errors
    /// Fails with the accepted forms when a term does not parse.
    pub fn parse(expr: &str) -> Result<Self> {
        let mut terms = Vec::new();
        for term in expr.split(',') {
            terms.push(parse_term(term.trim()).with_context(|| {
                format!(
                    "invalid status filter {term:?}: use 500, 4xx, >=400, >400, <=299, <300, \
                     !=200 or error, comma-separated"
                )
            })?);
        }
        Ok(Self(terms))
    }

    /// `status` is `None` for a request that failed without a response.
    #[must_use]
    pub fn matches(&self, status: Option<u16>) -> bool {
        for term in &self.0 {
            let hit = match (*term, status) {
                (StatusTerm::NoResponse, None) => true,
                (StatusTerm::NoResponse, Some(_)) | (_, None) => false,
                (StatusTerm::Exact(want), Some(got)) => got == want,
                (StatusTerm::Class(class), Some(got)) => got / 100 == class,
                (StatusTerm::AtLeast(min), Some(got)) => got >= min,
                (StatusTerm::AtMost(max), Some(got)) => got <= max,
                (StatusTerm::Not(other), Some(got)) => got != other,
            };
            if hit {
                return true;
            }
        }
        false
    }
}

fn parse_term(term: &str) -> Result<StatusTerm> {
    if term.eq_ignore_ascii_case("error") {
        return Ok(StatusTerm::NoResponse);
    }
    if let Some(class) = term.strip_suffix("xx").or_else(|| term.strip_suffix("XX")) {
        return Ok(StatusTerm::Class(class.parse()?));
    }
    let term = term.replace(' ', "");
    let parsed = if let Some(rest) = term.strip_prefix(">=") {
        StatusTerm::AtLeast(rest.parse()?)
    } else if let Some(rest) = term.strip_prefix("<=") {
        StatusTerm::AtMost(rest.parse()?)
    } else if let Some(rest) = term.strip_prefix("!=") {
        StatusTerm::Not(rest.parse()?)
    } else if let Some(rest) = term.strip_prefix('>') {
        StatusTerm::AtLeast(rest.parse::<u16>()?.saturating_add(1))
    } else if let Some(rest) = term.strip_prefix('<') {
        StatusTerm::AtMost(rest.parse::<u16>()?.saturating_sub(1))
    } else if let Some(rest) = term.strip_prefix('=') {
        StatusTerm::Exact(rest.parse()?)
    } else if term.is_empty() {
        bail!("empty term");
    } else {
        StatusTerm::Exact(term.parse()?)
    };
    Ok(parsed)
}

const LEVELS: [&str; 5] = ["debug", "log", "info", "warn", "error"];

/// What to keep. Every set field must match.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// Comma-separated types. `ws` matches every `ws.*` type.
    #[serde(rename = "type")]
    pub types: Option<String>,
    /// HTTP status expression, see [`StatusFilter`]. Keeps only `http` events.
    pub status: Option<String>,
    /// Case-insensitive substring of the URL (http and ws events).
    pub url: Option<String>,
    /// HTTP method, case-insensitive.
    pub method: Option<String>,
    /// Minimum log level: `debug`, `log`, `info`, `warn`, `error`. Keeps only `log` events.
    pub level: Option<String>,
    /// Exact `socketId`.
    pub socket: Option<String>,
    /// Case-insensitive substring anywhere in the event JSON.
    pub text: Option<String>,
    /// Only events with a greater seq.
    pub after_seq: Option<u64>,
}

/// A [`Filter`] with its expressions parsed once.
#[derive(Debug, Clone)]
pub struct Compiled {
    types: Vec<String>,
    status: Option<StatusFilter>,
    url: Option<String>,
    method: Option<String>,
    min_level: Option<usize>,
    socket: Option<String>,
    text: Option<String>,
    after_seq: Option<u64>,
}

impl Filter {
    /// # Errors
    /// Fails on an invalid status expression or log level.
    pub fn compile(&self) -> Result<Compiled> {
        let mut types = Vec::new();
        for kind in self.types.iter().flat_map(|types| types.split(',')) {
            let kind = kind.trim();
            if !kind.is_empty() {
                types.push(kind.to_owned());
            }
        }
        let status = self
            .status
            .as_deref()
            .map(StatusFilter::parse)
            .transpose()?;
        let min_level = match self.level.as_deref() {
            None => None,
            Some(level) => {
                let Some(index) = LEVELS
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(level))
                else {
                    bail!("invalid level {level:?}: use one of {}", LEVELS.join(", "));
                };
                Some(index)
            }
        };
        Ok(Compiled {
            types,
            status,
            url: self.url.as_deref().map(str::to_lowercase),
            method: self.method.as_deref().map(str::to_uppercase),
            min_level,
            socket: self.socket.clone(),
            text: self.text.as_deref().map(str::to_lowercase),
            after_seq: self.after_seq,
        })
    }
}

impl Compiled {
    pub fn matches(&self, event: &Value) -> bool {
        let kind = str_at(event, "/type").unwrap_or_default();
        if !self.types.is_empty() && !self.types.iter().any(|want| type_matches(want, kind)) {
            return false;
        }
        if let Some(after) = self.after_seq
            && event
                .get("seq")
                .and_then(Value::as_u64)
                .is_none_or(|seq| seq <= after)
        {
            return false;
        }
        if let Some(status) = &self.status
            && (kind != "http" || !status.matches(http_status(event)))
        {
            return false;
        }
        if let Some(url) = &self.url
            && !str_at(event, "/url").is_some_and(|value| value.to_lowercase().contains(url))
        {
            return false;
        }
        if let Some(method) = &self.method
            && str_at(event, "/method").is_none_or(|value| !value.eq_ignore_ascii_case(method))
        {
            return false;
        }
        if let Some(min) = self.min_level {
            let level =
                str_at(event, "/level").and_then(|level| LEVELS.iter().position(|l| *l == level));
            if kind != "log" || level.is_none_or(|level| level < min) {
                return false;
            }
        }
        if let Some(socket) = &self.socket
            && str_at(event, "/socketId") != Some(socket.as_str())
        {
            return false;
        }
        if let Some(text) = &self.text
            && !event.to_string().to_lowercase().contains(text)
        {
            return false;
        }
        true
    }

    /// The last `limit` matching events, in order.
    #[must_use]
    pub fn apply(&self, events: Vec<Value>, limit: usize) -> Vec<Value> {
        let mut kept = Vec::new();
        for event in events {
            if self.matches(&event) {
                kept.push(event);
            }
        }
        let skip = kept.len().saturating_sub(limit);
        kept.split_off(skip)
    }
}

fn type_matches(want: &str, kind: &str) -> bool {
    kind == want
        || kind
            .strip_prefix(want)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn str_at<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    event.pointer(pointer).and_then(Value::as_str)
}

fn http_status(event: &Value) -> Option<u16> {
    let status = event.pointer("/response/status").and_then(Value::as_u64)?;
    u16::try_from(status).ok()
}

/// One line for humans: `GET 401 182ms https://...`.
pub fn summary(event: &Value) -> String {
    let kind = str_at(event, "/type").unwrap_or("?");
    let url = str_at(event, "/url").unwrap_or_default();
    match kind {
        "http" => http_summary(event, url),
        "ws.connect" | "ws.open" => url.to_owned(),
        "ws.frame" => {
            let dir = if str_at(event, "/dir") == Some("out") {
                "->"
            } else {
                "<-"
            };
            let data = event.get("data").map(body_preview).unwrap_or_default();
            format!("{dir} {data}")
        }
        "ws.close" => {
            let mut out = format!("by {}", str_at(event, "/initiator").unwrap_or("?"));
            if let Some(code) = event.get("code").and_then(Value::as_u64) {
                let _ = write!(out, " code={code}");
            }
            if let Some(reason) = str_at(event, "/reason") {
                let _ = write!(out, " reason={reason}");
            }
            out
        }
        "ws.error" => str_at(event, "/message").unwrap_or_default().to_owned(),
        "log" => format!(
            "[{}] {}",
            str_at(event, "/level").unwrap_or("log"),
            str_at(event, "/message").unwrap_or_default()
        ),
        "error" => format!(
            "{}{}: {}",
            if event.get("fatal").and_then(Value::as_bool) == Some(true) {
                "FATAL "
            } else {
                ""
            },
            str_at(event, "/name").unwrap_or("Error"),
            str_at(event, "/message").unwrap_or_default()
        ),
        "session" => [
            str_at(event, "/app"),
            str_at(event, "/platform"),
            str_at(event, "/device/model"),
            str_at(event, "/build/version"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" "),
        _ => event.to_string(),
    }
}

fn http_summary(event: &Value, url: &str) -> String {
    let method = str_at(event, "/method").unwrap_or("?");
    let duration = event
        .get("durationMs")
        .and_then(Value::as_f64)
        .unwrap_or_default();
    let outcome = match event.pointer("/response/status").and_then(Value::as_u64) {
        Some(status) => status.to_string(),
        None => format!("ERR {}", str_at(event, "/error/name").unwrap_or("Error")),
    };
    format!("{method} {outcome} {duration:.0}ms {url}")
}

/// A short preview of a Body: compact JSON or the text.
pub fn body_preview(body: &Value) -> String {
    match str_at(body, "/kind") {
        Some("json") => body.get("json").map(Value::to_string).unwrap_or_default(),
        Some("text") => str_at(body, "/text").unwrap_or_default().to_owned(),
        Some("binary") => {
            format!(
                "<binary {} bytes>",
                body.get("size").and_then(Value::as_u64).unwrap_or(0)
            )
        }
        _ => body.to_string(),
    }
}

/// Cuts `text` to at most `max` chars, marking the cut.
#[must_use]
pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn http(status: Option<u16>) -> Value {
        match status {
            Some(status) => json!({"type": "http", "seq": 1, "method": "GET",
                "url": "https://api.x/v1/Me", "response": {"status": status, "headers": {}}}),
            None => json!({"type": "http", "seq": 1, "method": "GET", "url": "https://api.x",
                "error": {"name": "TypeError", "message": "Network request failed"}}),
        }
    }

    #[test]
    fn status_expressions() {
        let cases = [
            (">=400", 401, true),
            (">=400", 399, false),
            (">400", 400, false),
            ("<300", 299, true),
            ("<=299", 300, false),
            ("4xx", 404, true),
            ("4xx", 500, false),
            ("!=200", 204, true),
            ("500", 500, true),
            ("4xx,5xx", 503, true),
        ];
        for (expr, status, expected) in cases {
            let filter = StatusFilter::parse(expr).unwrap();
            assert_eq!(filter.matches(Some(status)), expected, "{expr} vs {status}");
        }
        let errors = StatusFilter::parse("error").unwrap();
        assert!(errors.matches(None));
        assert!(!errors.matches(Some(500)));
        assert!(!StatusFilter::parse(">=400").unwrap().matches(None));
    }

    #[test]
    fn invalid_status_explains_the_syntax() {
        let error = StatusFilter::parse(">=abc").unwrap_err();
        assert!(format!("{error:#}").contains("4xx"));
    }

    #[test]
    fn filter_by_type_prefix_status_and_url() {
        let frame = json!({"type": "ws.frame", "seq": 2, "url": "wss://ws.x", "dir": "in",
            "socketId": "s.ws1", "data": {"size": 2, "kind": "json", "json": {}}});
        let filter = Filter {
            types: Some("ws".into()),
            ..Filter::default()
        }
        .compile()
        .unwrap();
        assert!(filter.matches(&frame));
        assert!(!filter.matches(&http(Some(200))));

        let filter = Filter {
            status: Some(">=400".into()),
            url: Some("/v1/me".into()),
            ..Filter::default()
        }
        .compile()
        .unwrap();
        assert!(filter.matches(&http(Some(401))));
        assert!(!filter.matches(&http(Some(200))));
        assert!(!filter.matches(&frame));
    }

    #[test]
    fn filter_by_level_and_text_and_limit() {
        let warn = json!({"type": "log", "seq": 3, "level": "warn", "message": "Slow Render"});
        let debug = json!({"type": "log", "seq": 4, "level": "debug", "message": "tick"});
        let filter = Filter {
            level: Some("info".into()),
            ..Filter::default()
        }
        .compile()
        .unwrap();
        assert!(filter.matches(&warn));
        assert!(!filter.matches(&debug));

        let filter = Filter {
            text: Some("slow render".into()),
            ..Filter::default()
        }
        .compile()
        .unwrap();
        assert_eq!(
            filter.apply(vec![warn.clone(), debug.clone()], 10),
            vec![warn.clone()]
        );

        let all = Filter::default().compile().unwrap();
        assert_eq!(all.apply(vec![warn, debug.clone()], 1), vec![debug]);
    }

    #[test]
    fn summaries() {
        let mut ok = http(Some(401));
        ok["durationMs"] = json!(182.4);
        assert_eq!(summary(&ok), "GET 401 182ms https://api.x/v1/Me");
        assert!(summary(&http(None)).starts_with("GET ERR TypeError"));
        assert_eq!(clip("abcdef", 4), "abc…");
    }
}
