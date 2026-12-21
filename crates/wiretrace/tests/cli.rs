//! Runs the `wiretrace` binary against a fixture session: CLI queries and the MCP server on stdio.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers should fail loudly on setup errors"
)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const SESSION: &str = "20261208-142233-k3f9";

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let base = |seq: u64, kind: &str| {
        json!({"v": 1, "id": format!("{SESSION}.{seq}"), "sessionId": SESSION, "seq": seq,
            "ts": 1_765_178_553_000_u64 + seq * 100, "type": kind})
    };
    let mut lines = Vec::new();
    let mut session = base(0, "session");
    session["app"] = json!("demo-app");
    session["platform"] = json!("ios");
    session["device"] = json!({"model": "iPhone16,1"});
    session["build"] = json!({"version": "3.12.0"});
    session["sdkVersion"] = json!("0.1.0");
    lines.push(session);
    for (seq, status) in [(1, 200), (2, 401)] {
        let mut http = base(seq, "http");
        http["method"] = json!("GET");
        http["url"] = json!("https://api.example.com/v1/me");
        http["request"] = json!({"headers": {}});
        http["response"] = json!({"status": status, "headers": {},
            "body": {"size": 10, "kind": "json", "json": {"code": status}}});
        http["durationMs"] = json!(42.0);
        lines.push(http);
    }
    let mut failed = base(3, "http");
    failed["method"] = json!("POST");
    failed["url"] = json!("https://api.example.com/v1/orders");
    failed["request"] = json!({"headers": {}});
    failed["error"] = json!({"name": "TypeError", "message": "Network request failed"});
    failed["durationMs"] = json!(5.0);
    lines.push(failed);
    let mut connect = base(4, "ws.connect");
    connect["socketId"] = json!(format!("{SESSION}.ws1"));
    connect["url"] = json!("wss://ws.example.com");
    lines.push(connect);
    let mut frame = base(5, "ws.frame");
    frame["socketId"] = json!(format!("{SESSION}.ws1"));
    frame["url"] = json!("wss://ws.example.com");
    frame["dir"] = json!("in");
    frame["data"] = json!({"size": 20, "kind": "json", "json": {"channel": "ticker"}});
    lines.push(frame);
    let mut log = base(6, "log");
    log["level"] = json!("warn");
    log["message"] = json!("slow render on Markets");
    lines.push(log);

    let sessions = dir.path().join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let mut text = String::new();
    for line in &lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    std::fs::write(sessions.join(format!("{SESSION}.jsonl")), text).unwrap();
    dir
}

fn wiretrace(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wiretrace"))
        .arg("--dir")
        .arg(dir.path())
        .args(args)
        .output()
        .unwrap()
}

fn json_lines(output: &Output) -> Vec<Value> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn ids(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn sessions_lists_the_fixture() {
    let dir = fixture();
    let sessions = json_lines(&wiretrace(&dir, &["sessions", "--json"]));
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["id"], SESSION);
    assert_eq!(sessions[0]["events"], 6);
    assert_eq!(sessions[0]["device"], "iPhone16,1");
    assert_eq!(sessions[0]["name"], Value::Null);
}

#[test]
fn rename_names_a_session_for_sessions_and_mcp() {
    let dir = fixture();
    let renamed = wiretrace(&dir, &["rename", SESSION, "checkout bug"]);
    assert!(renamed.status.success());
    assert_eq!(
        String::from_utf8_lossy(&renamed.stdout),
        format!("{SESSION} is now \"checkout bug\"\n")
    );
    let table = wiretrace(&dir, &["sessions"]);
    assert!(String::from_utf8_lossy(&table.stdout).contains("\"checkout bug\""));
    let sessions = json_lines(&wiretrace(&dir, &["sessions", "--json"]));
    assert_eq!(sessions[0]["name"], "checkout bug");
    let (is_error, listed) = McpClient::start(&dir).call("list_sessions", &json!({}));
    assert!(!is_error);
    assert_eq!(listed[0]["name"], "checkout bug");

    assert!(wiretrace(&dir, &["rename", SESSION]).status.success());
    let sessions = json_lines(&wiretrace(&dir, &["sessions", "--json"]));
    assert_eq!(sessions[0]["name"], Value::Null);

    let missing = wiretrace(&dir, &["rename", "20261208-000000-none", "x"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("not found"));
}

#[test]
fn tail_filters_by_status_type_level_and_text() {
    let dir = fixture();
    let failing = json_lines(&wiretrace(&dir, &["tail", "--json", "--status", ">=400"]));
    assert_eq!(ids(&failing), vec![format!("{SESSION}.2")]);

    let errors = json_lines(&wiretrace(
        &dir,
        &["tail", "--json", "--status", "4xx,error"],
    ));
    assert_eq!(
        ids(&errors),
        vec![format!("{SESSION}.2"), format!("{SESSION}.3")]
    );

    let ws = json_lines(&wiretrace(&dir, &["tail", "--json", "--type", "ws"]));
    assert_eq!(
        ids(&ws),
        vec![format!("{SESSION}.4"), format!("{SESSION}.5")]
    );

    let warns = json_lines(&wiretrace(&dir, &["tail", "--json", "--level", "warn"]));
    assert_eq!(ids(&warns), vec![format!("{SESSION}.6")]);

    let ticker = json_lines(&wiretrace(&dir, &["tail", "--json", "-g", "TICKER"]));
    assert_eq!(ids(&ticker), vec![format!("{SESSION}.5")]);

    let last_two = json_lines(&wiretrace(
        &dir,
        &["tail", "--json", "-n", "2", "--session", SESSION],
    ));
    assert_eq!(
        ids(&last_two),
        vec![format!("{SESSION}.5"), format!("{SESSION}.6")]
    );
}

#[test]
fn tail_prints_readable_rows() {
    let dir = fixture();
    let output = wiretrace(&dir, &["tail", "--type", "http"]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<&str> = stdout.lines().collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[1],
        format!("{SESSION}.2  +0.200s  http        GET 401 42ms https://api.example.com/v1/me")
    );
    assert!(rows[2].contains("POST ERR TypeError"));
}

#[test]
fn show_prints_one_event() {
    let dir = fixture();
    let output = wiretrace(&dir, &["show", &format!("{SESSION}.2")]);
    assert!(output.status.success());
    let event: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(event["response"]["body"]["json"]["code"], 401);
}

#[test]
fn bad_input_fails_with_a_hint() {
    let dir = fixture();
    let output = wiretrace(&dir, &["show", "nope"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("<sessionId>.<seq>"));

    let output = wiretrace(&dir, &["tail", "--status", ">=abc"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("4xx"));

    let empty = tempfile::tempdir().unwrap();
    let output = wiretrace(&empty, &["tail"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("start the hub"));
}

/// Speaks MCP JSON-RPC to `wiretrace mcp` over stdio.
struct McpClient {
    child: std::process::Child,
    stdout: BufReader<std::process::ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn start(dir: &tempfile::TempDir) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wiretrace"))
            .arg("--dir")
            .arg(dir.path())
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self {
            child,
            stdout,
            next_id: 1,
        };
        client.request(
            "initialize",
            &json!({"protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"}}),
        );
        client.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn write(&mut self, message: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "MCP server exited"
            );
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message;
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> (bool, Value) {
        let reply = self.request("tools/call", &json!({"name": tool, "arguments": arguments}));
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        let is_error = result["isError"].as_bool().unwrap_or(false);
        (
            is_error,
            serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
        )
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
fn mcp_server_lists_and_queries() {
    let dir = fixture();
    let mut mcp = McpClient::start(&dir);

    let tools = mcp.request("tools/list", &json!({}));
    let mut names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, vec!["get_event", "list_sessions", "query_events"]);

    let (is_error, sessions) = mcp.call("list_sessions", &json!({}));
    assert!(!is_error);
    assert_eq!(sessions[0]["id"], SESSION);

    let (_, failing) = mcp.call("query_events", &json!({"status": ">=400"}));
    assert_eq!(failing["session"], SESSION);
    assert_eq!(failing["lastSeq"], 6);
    assert_eq!(
        failing["events"][0]["summary"],
        "GET 401 42ms https://api.example.com/v1/me"
    );

    let (_, full) = mcp.call("query_events", &json!({"type": "ws.frame", "full": true}));
    assert_eq!(full["events"][0]["data"]["json"]["channel"], "ticker");

    let (_, newer) = mcp.call("query_events", &json!({"afterSeq": 5}));
    assert_eq!(newer["events"].as_array().unwrap().len(), 1);

    let (_, event) = mcp.call("get_event", &json!({"id": format!("{SESSION}.3")}));
    assert_eq!(event["error"]["name"], "TypeError");

    let reply = mcp.request(
        "tools/call",
        &json!({"name": "query_events", "arguments": {"stauts": "500"}}),
    );
    assert!(
        reply.to_string().contains("stauts"),
        "unknown params are rejected: {reply}"
    );

    let (is_error, message) = mcp.call("query_events", &json!({"status": "bogus"}));
    assert!(is_error);
    assert!(message.as_str().unwrap().contains("4xx"));
}

#[test]
fn reads_sessions_from_the_home_directory_by_default() {
    let home = tempfile::tempdir().unwrap();
    let data = fixture();
    std::fs::rename(data.path(), home.path().join(".wiretrace")).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_wiretrace"))
        .args(["sessions", "--json"])
        .env("HOME", home.path())
        .env_remove("WIRETRACE_DIR")
        .output()
        .unwrap();

    assert_eq!(json_lines(&output).len(), 1);
}
