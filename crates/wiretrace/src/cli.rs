//! `wiretrace` command line: run the hub, list sessions, tail and show events.

use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use serde_json::Value;

use crate::hub::{self, HubOptions};
use crate::query::{self, Filter};
use crate::store::{self, DataDir, SessionSummary};

#[derive(Debug, Parser)]
#[command(
    name = "wiretrace",
    version,
    about = "Debug events from apps: hub, CLI and MCP server"
)]
pub struct Cli {
    /// Data directory holding `sessions/*.jsonl` [default: <repo>/.wiretrace]
    #[arg(long, env = "WIRETRACE_DIR", global = true)]
    pub dir: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the hub: app ingest on /ingest, web UI on /
    Hub {
        /// Address to bind. 0.0.0.0 lets phones on the LAN send events; reading them from
        /// another machine needs the token printed at start
        #[arg(long, default_value = "0.0.0.0")]
        host: IpAddr,
        #[arg(long, env = "WIRETRACE_PORT", default_value_t = hub::DEFAULT_PORT)]
        port: u16,
        /// Do not advertise the hub over Bonjour
        #[arg(long)]
        no_bonjour: bool,
    },
    /// List sessions, most recent first
    Sessions {
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
        /// Print JSON lines instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Name a session, as shown by `sessions`, the web UI and the MCP server
    Rename {
        /// Session id, as printed by `sessions`
        session: String,
        /// The new name; leave it out or pass "" to clear the name
        #[arg(default_value = "")]
        name: String,
    },
    /// Print the last events of a session, optionally following new ones
    Tail(TailArgs),
    /// Print one event as pretty JSON
    Show {
        /// `<sessionId>.<seq>`, as printed by `tail`
        id: String,
    },
    /// Run the MCP server on stdio
    Mcp,
}

#[derive(Debug, Args)]
pub struct TailArgs {
    /// Session id [default: the most recently written]
    #[arg(short, long)]
    pub session: Option<String>,
    /// Comma-separated event types; `ws` matches every ws.* type
    #[arg(short = 't', long = "type")]
    pub types: Option<String>,
    /// HTTP status: 500, 4xx, >=400, <300, !=200, error (no response); comma means OR
    #[arg(long)]
    pub status: Option<String>,
    /// Case-insensitive URL substring
    #[arg(short, long)]
    pub url: Option<String>,
    #[arg(short, long)]
    pub method: Option<String>,
    /// Minimum log level: debug, log, info, warn, error
    #[arg(short, long)]
    pub level: Option<String>,
    /// Exact socketId
    #[arg(long)]
    pub socket: Option<String>,
    /// Case-insensitive substring anywhere in the event JSON
    #[arg(short = 'g', long)]
    pub text: Option<String>,
    /// Number of matching events to print
    #[arg(short = 'n', long, default_value_t = 50)]
    pub limit: usize,
    /// Keep printing new events
    #[arg(short, long)]
    pub follow: bool,
    /// Print raw JSON lines
    #[arg(long)]
    pub json: bool,
}

impl TailArgs {
    fn filter(&self) -> Filter {
        Filter {
            types: self.types.clone(),
            status: self.status.clone(),
            url: self.url.clone(),
            method: self.method.clone(),
            level: self.level.clone(),
            socket: self.socket.clone(),
            text: self.text.clone(),
            after_seq: None,
        }
    }
}

/// Runs one command.
///
/// # Errors
/// Returns the command's failure, with context for the user.
pub async fn run(cli: Cli) -> Result<()> {
    let dir = cli.dir.map_or_else(DataDir::repo_default, DataDir::new);
    let result = match cli.command {
        Command::Hub {
            host,
            port,
            no_bonjour,
        } => {
            hub::run(HubOptions {
                host,
                port,
                dir,
                bonjour: !no_bonjour,
            })
            .await
        }
        Command::Sessions { limit, json } => sessions(&dir, limit, json).await,
        Command::Rename { session, name } => rename(&dir, &session, &name).await,
        Command::Tail(args) => tail(&dir, &args).await,
        Command::Show { id } => show(&dir, &id).await,
        Command::Mcp => crate::mcp::run(dir).await,
    };
    match result {
        Err(error) if is_broken_pipe(&error) => Ok(()),
        other => other,
    }
}

fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|io| io.kind() == ErrorKind::BrokenPipe)
}

async fn sessions(dir: &DataDir, limit: usize, json: bool) -> Result<()> {
    let sessions = store::list_sessions(dir).await?;
    let mut out = std::io::stdout().lock();
    for session in sessions.iter().take(limit) {
        if json {
            writeln!(out, "{}", serde_json::to_string(session)?)?;
        } else {
            writeln!(out, "{}", session_row(session))?;
        }
    }
    if sessions.is_empty() && !json {
        writeln!(out, "no sessions yet in {}", dir.sessions().display())?;
    }
    Ok(())
}

fn session_row(session: &SessionSummary) -> String {
    let field = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
    let row = format!(
        "{}  {:<14} {:<8} {:<14} {:<8} {} events",
        session.id,
        field(&session.app),
        field(&session.platform),
        field(&session.device),
        field(&session.version),
        session.events
    );
    match &session.name {
        Some(name) => format!("{row}  \"{name}\""),
        None => row,
    }
}

async fn rename(dir: &DataDir, session: &str, name: &str) -> Result<()> {
    let name = store::rename_session(dir, session, name).await?;
    let mut out = std::io::stdout().lock();
    match name {
        Some(name) => writeln!(out, "{session} is now \"{name}\"")?,
        None => writeln!(out, "{session} has no name")?,
    }
    Ok(())
}

async fn tail(dir: &DataDir, args: &TailArgs) -> Result<()> {
    let session = match &args.session {
        Some(session) => session.clone(),
        None => store::latest_session(dir).await?,
    };
    let filter = args.filter().compile()?;
    let events = store::read_session(dir, &session).await?;
    let start = store::session_start(&events).unwrap_or_default();
    let mut last_seq = last_seq(&events);
    print_events(&filter.apply(events, args.limit), start, args.json)?;
    if !args.follow {
        return Ok(());
    }
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let events = store::read_session(dir, &session).await?;
        let mut fresh = Vec::new();
        for event in events {
            if event
                .get("seq")
                .and_then(Value::as_u64)
                .is_some_and(|seq| seq > last_seq)
            {
                fresh.push(event);
            }
        }
        last_seq = last_seq.max(self::last_seq(&fresh));
        print_events(&filter.apply(fresh, usize::MAX), start, args.json)?;
    }
}

fn last_seq(events: &[Value]) -> u64 {
    let mut last = 0;
    for event in events {
        last = last.max(event.get("seq").and_then(Value::as_u64).unwrap_or(0));
    }
    last
}

fn print_events(events: &[Value], start: u64, json: bool) -> Result<()> {
    let mut out = std::io::stdout().lock();
    for event in events {
        if json {
            writeln!(out, "{event}")?;
        } else {
            writeln!(out, "{}", event_row(event, start))?;
        }
    }
    out.flush()?;
    Ok(())
}

/// `<id>  +12.345s  http        GET 401 182ms https://...`
pub fn event_row(event: &Value, start: u64) -> String {
    let id = event.get("id").and_then(Value::as_str).unwrap_or("?");
    let ts = event.get("ts").and_then(Value::as_u64).unwrap_or(start);
    let millis = ts.saturating_sub(start);
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("?");
    let summary = query::clip(&query::summary(event), 200);
    format!(
        "{id}  +{}.{:03}s  {kind:<10}  {summary}",
        millis / 1000,
        millis % 1000
    )
}

async fn show(dir: &DataDir, id: &str) -> Result<()> {
    let event = store::get_event(dir, id).await?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", serde_json::to_string_pretty(&event)?)?;
    Ok(())
}
