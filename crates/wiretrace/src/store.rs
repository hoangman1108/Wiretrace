//! Session files: `<dir>/sessions/<sessionId>.jsonl`, plus an optional
//! `<sessionId>.meta.json` holding what the user set on the session (its name).
//! The JSONL file stays exactly what the app sent.
//!
//! The hub writes through [`SessionWriter`]. The CLI, MCP server and web UI
//! read through the free functions, which parse lines loosely as JSON so a
//! line of an event type this build does not know is still shown.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::fs::{self, File, OpenOptions};
use tokio::io::AsyncWriteExt;
use wiretrace_schema::{Event, EventKind, HubStamp, SCHEMA_VERSION};

/// Where session files live. Resolved from `--dir`, `WIRETRACE_DIR`, or `~/.wiretrace`.
#[derive(Debug, Clone)]
pub struct DataDir(PathBuf);

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    /// `dir` when given, else `~/.wiretrace`, so the app, the hub and the CLI agree without
    /// configuration.
    ///
    /// # Errors
    /// Fails when `dir` is `None` and the home directory is unknown.
    pub fn resolve(dir: Option<PathBuf>) -> Result<Self> {
        if let Some(dir) = dir {
            return Ok(Self(dir));
        }
        let home = std::env::home_dir()
            .context("find the home directory; set WIRETRACE_DIR to choose a data directory")?;
        Ok(Self(home.join(".wiretrace")))
    }

    #[must_use]
    pub fn sessions(&self) -> PathBuf {
        self.0.join("sessions")
    }

    /// # Errors
    /// Fails when `session_id` is not a valid session id.
    pub fn session_file(&self, session_id: &str) -> Result<PathBuf> {
        validate_session_id(session_id)?;
        Ok(self.sessions().join(format!("{session_id}.jsonl")))
    }

    /// # Errors
    /// Fails when `session_id` is not a valid session id.
    pub fn meta_file(&self, session_id: &str) -> Result<PathBuf> {
        validate_session_id(session_id)?;
        Ok(self.sessions().join(format!("{session_id}.meta.json")))
    }
}

/// Longest session name accepted, in characters.
pub const MAX_NAME_CHARS: usize = 80;

/// What the user set on a session, kept beside its JSONL file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct SessionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

/// Session ids become file names, so only `[A-Za-z0-9_-]` is accepted.
///
/// # Errors
/// Fails with the accepted form when `id` does not match it.
pub fn validate_session_id(id: &str) -> Result<()> {
    let valid_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if id.is_empty() || id.len() > 64 || !id.chars().all(valid_char) {
        bail!("invalid session id {id:?}: expected 1-64 chars of [A-Za-z0-9_-]");
    }
    Ok(())
}

/// The fields every line must have. Everything else is kept as sent.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub v: u8,
    pub id: String,
    pub session_id: String,
    pub seq: u64,
    pub ts: u64,
    #[serde(rename = "type")]
    pub kind: String,
}

/// Appends events of one session, dropping any seq already stored.
#[derive(Debug)]
pub struct SessionWriter {
    session_id: String,
    file: File,
    last_seq: u64,
}

impl SessionWriter {
    /// Opens the session's file, creating it with `session` as line 1 when new.
    ///
    /// # Errors
    /// Fails when `session` is not a session line, its id is invalid, or the file cannot be written.
    pub async fn open(dir: &DataDir, session: Event, remote: Option<String>) -> Result<Self> {
        let session_id = session.base.session_id.0.clone();
        let path = dir.session_file(&session_id)?;
        let EventKind::Session(mut info) = session.kind else {
            bail!("hello for {session_id} must carry a session line, got another event type");
        };
        fs::create_dir_all(dir.sessions())
            .await
            .context("create sessions dir")?;
        let existing_last_seq = last_seq_in(&path).await?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await
            .with_context(|| format!("open {}", path.display()))?;
        let last_seq = if let Some(seq) = existing_last_seq {
            seq
        } else {
            info.hub = Some(HubStamp {
                received_at: now_ms(),
                remote_address: remote,
            });
            let line = Event {
                base: session.base,
                kind: EventKind::Session(info),
            };
            let mut text = serde_json::to_string(&line).context("serialize session line")?;
            text.push('\n');
            file.write_all(text.as_bytes())
                .await
                .context("write session line")?;
            file.flush().await.context("flush session line")?;
            0
        };
        Ok(Self {
            session_id,
            file,
            last_seq,
        })
    }

    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// Appends events with a valid envelope for this session and a new seq.
    /// Returns the events written, for live listeners.
    ///
    /// # Errors
    /// Fails when the file cannot be written.
    pub async fn append(&mut self, events: Vec<Value>) -> Result<Vec<Value>> {
        let mut written = Vec::with_capacity(events.len());
        let mut buffer = String::new();
        for event in events {
            let envelope = match Envelope::deserialize(&event) {
                Ok(envelope) => envelope,
                Err(error) => {
                    tracing::warn!(session = %self.session_id, %error, "dropping event without a valid envelope");
                    continue;
                }
            };
            if envelope.v != SCHEMA_VERSION || envelope.session_id != self.session_id {
                tracing::warn!(session = %self.session_id, id = %envelope.id, "dropping event of another version or session");
                continue;
            }
            if envelope.seq <= self.last_seq {
                continue;
            }
            self.last_seq = envelope.seq;
            buffer.push_str(&serde_json::to_string(&event).context("serialize event")?);
            buffer.push('\n');
            written.push(event);
        }
        if !buffer.is_empty() {
            self.file
                .write_all(buffer.as_bytes())
                .await
                .context("append events")?;
            self.file.flush().await.context("flush events")?;
        }
        Ok(written)
    }
}

/// The highest seq in an existing file, `None` when the file does not exist.
async fn last_seq_in(path: &Path) -> Result<Option<u64>> {
    let text = match fs::read_to_string(path).await {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let mut last = 0;
    for line in text.lines() {
        if let Ok(envelope) = serde_json::from_str::<Envelope>(line) {
            last = last.max(envelope.seq);
        }
    }
    Ok(Some(last))
}

#[must_use]
pub fn now_ms() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// One row of `wiretrace sessions` and `list_sessions`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    /// Set by the user with `wiretrace rename` or the web UI.
    pub name: Option<String>,
    pub app: Option<String>,
    pub platform: Option<String>,
    pub device: Option<String>,
    pub version: Option<String>,
    pub started_at: Option<u64>,
    /// Lines after the session line.
    pub events: usize,
    /// Epoch ms of the file's last write.
    pub updated_at: u64,
}

/// Sessions, most recently written first.
///
/// # Errors
/// Fails when the sessions directory exists but cannot be read.
pub async fn list_sessions(dir: &DataDir) -> Result<Vec<SessionSummary>> {
    let mut entries = match fs::read_dir(dir.sessions()).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("read sessions dir"),
    };
    let mut sessions = Vec::new();
    while let Some(entry) = entries.next_entry().await.context("read sessions dir")? {
        let path = entry.path();
        let Some(id) = session_id_of(&path) else {
            continue;
        };
        let modified = entry.metadata().await.and_then(|meta| meta.modified()).ok();
        let updated_at = modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        let text = fs::read_to_string(&path).await.unwrap_or_default();
        let mut summary = summarize(id, &text, updated_at);
        summary.name = read_meta(dir, &summary.id).await.name;
        sessions.push(summary);
    }
    sessions.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(sessions)
}

fn session_id_of(path: &Path) -> Option<String> {
    if path.extension()? != "jsonl" {
        return None;
    }
    let id = path.file_stem()?.to_str()?.to_owned();
    validate_session_id(&id).ok()?;
    Some(id)
}

fn summarize(id: String, text: &str, updated_at: u64) -> SessionSummary {
    let mut lines = text.lines();
    let first: Value = lines
        .next()
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    let field = |pointer: &str| {
        first
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    SessionSummary {
        name: None,
        app: field("/app"),
        platform: field("/platform"),
        device: field("/device/model"),
        version: field("/build/version"),
        started_at: first.get("ts").and_then(Value::as_u64),
        events: lines.filter(|line| !line.trim().is_empty()).count(),
        updated_at,
        id,
    }
}

/// The most recently written session.
///
/// # Errors
/// Fails when there is no session yet.
pub async fn latest_session(dir: &DataDir) -> Result<String> {
    let sessions = list_sessions(dir).await?;
    let Some(latest) = sessions.into_iter().next() else {
        bail!(
            "no sessions in {}: start the hub and open the app",
            dir.sessions().display()
        );
    };
    Ok(latest.id)
}

/// Every parseable line of a session, line 1 included. Bad lines are skipped with a warning.
///
/// # Errors
/// Fails when the session does not exist.
pub async fn read_session(dir: &DataDir, session_id: &str) -> Result<Vec<Value>> {
    let path = dir.session_file(session_id)?;
    let text = fs::read_to_string(&path)
        .await
        .with_context(|| format!("session {session_id} not found at {}", path.display()))?;
    Ok(parse_lines(&text))
}

/// Removes a session file and its meta file.
///
/// # Errors
/// Fails when the id is invalid or the session does not exist.
pub async fn delete_session(dir: &DataDir, session_id: &str) -> Result<()> {
    let path = dir.session_file(session_id)?;
    fs::remove_file(&path)
        .await
        .with_context(|| format!("session {session_id} not found at {}", path.display()))?;
    remove_if_exists(&dir.meta_file(session_id)?).await
}

async fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path).await {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// A missing or unreadable meta file reads as no meta: the session still lists.
async fn read_meta(dir: &DataDir, session_id: &str) -> SessionMeta {
    let Ok(path) = dir.meta_file(session_id) else {
        return SessionMeta::default();
    };
    let Ok(text) = fs::read_to_string(&path).await else {
        return SessionMeta::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|error| {
        tracing::warn!(path = %path.display(), %error, "ignoring unreadable session meta");
        SessionMeta::default()
    })
}

/// Trims `name`; an empty name means none.
///
/// # Errors
/// Fails when the name is too long or holds control characters.
pub fn normalize_name(name: &str) -> Result<Option<String>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        bail!("session name is longer than {MAX_NAME_CHARS} characters");
    }
    if name.chars().any(char::is_control) {
        bail!("session name must not contain control characters such as newlines");
    }
    Ok(Some(name.to_owned()))
}

/// Names a session, or clears its name when `name` is blank. Returns the stored name.
///
/// # Errors
/// Fails when the session does not exist, the name is invalid, or the meta file cannot be written.
pub async fn rename_session(dir: &DataDir, session_id: &str, name: &str) -> Result<Option<String>> {
    let session = dir.session_file(session_id)?;
    if !fs::try_exists(&session).await.unwrap_or(false) {
        bail!("session {session_id} not found at {}", session.display());
    }
    let path = dir.meta_file(session_id)?;
    let Some(name) = normalize_name(name)? else {
        remove_if_exists(&path).await?;
        return Ok(None);
    };
    let meta = SessionMeta {
        name: Some(name.clone()),
    };
    // Written aside then renamed, so a reader never sees half a file.
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string(&meta).context("serialize session meta")?;
    fs::write(&temp, text)
        .await
        .with_context(|| format!("write {}", temp.display()))?;
    fs::rename(&temp, &path)
        .await
        .with_context(|| format!("write {}", path.display()))?;
    Ok(Some(name))
}

pub fn parse_lines(text: &str) -> Vec<Value> {
    let mut events = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(line) {
            Ok(event) => events.push(event),
            Err(error) => tracing::warn!(line = index + 1, %error, "skipping unparseable line"),
        }
    }
    events
}

/// Looks an event up by `<sessionId>.<seq>`.
///
/// # Errors
/// Fails when the id is malformed or the event does not exist.
pub async fn get_event(dir: &DataDir, event_id: &str) -> Result<Value> {
    let Some((session_id, seq)) = event_id.rsplit_once('.') else {
        bail!("invalid event id {event_id:?}: expected <sessionId>.<seq>");
    };
    let seq: u64 = seq
        .parse()
        .with_context(|| format!("invalid event id {event_id:?}: seq must be a number"))?;
    let events = read_session(dir, session_id).await?;
    for event in events {
        if event.get("seq").and_then(Value::as_u64) == Some(seq) {
            return Ok(event);
        }
    }
    bail!("event {event_id} not found in session {session_id}")
}

/// Session start time per session id, used to print relative times.
pub fn session_start(events: &[Value]) -> Option<u64> {
    events
        .first()
        .and_then(|first| first.get("ts"))
        .and_then(Value::as_u64)
}
