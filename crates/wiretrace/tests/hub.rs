//! Drives a real hub over TCP: ingest, dedupe on resend, reconnect, live feed and the read API.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers should fail loudly on setup errors"
)]

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wiretrace::hub::{self, HubState};
use wiretrace::store::DataDir;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const SESSION: &str = "20261208-142233-k3f9";

async fn start_hub() -> (SocketAddr, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = HubState::new(DataDir::new(dir.path()), "test-token".to_owned());
    tokio::spawn(hub::serve(listener, state));
    (address, dir)
}

async fn connect(address: SocketAddr, path: &str) -> Socket {
    connect_async(format!("ws://{address}{path}"))
        .await
        .unwrap()
        .0
}

fn session_line(session: &str) -> Value {
    json!({
        "v": 1, "id": format!("{session}.0"), "sessionId": session, "seq": 0, "ts": 1000,
        "type": "session", "app": "demo-app", "platform": "ios",
        "device": {"model": "iPhone16,1", "simulator": true}, "build": {"version": "3.12.0"},
        "sdkVersion": "0.1.0",
    })
}

fn http_event(seq: u64, status: u16) -> Value {
    json!({
        "v": 1, "id": format!("{SESSION}.{seq}"), "sessionId": SESSION, "seq": seq, "ts": 1000 + seq,
        "type": "http", "method": "GET", "url": "https://api.example.com/v1/me",
        "request": {"headers": {"authorization": "[redacted]"}},
        "response": {"status": status, "headers": {}}, "durationMs": 12.5,
    })
}

async fn send(socket: &mut Socket, message: &Value) {
    socket
        .send(Message::Text(message.to_string().into()))
        .await
        .unwrap();
}

async fn recv_json(socket: &mut Socket) -> Value {
    let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("hub replied in time")
        .expect("socket open")
        .unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn hello(socket: &mut Socket, session: &str) -> Value {
    send(
        socket,
        &json!({"t": "hello", "session": session_line(session)}),
    )
    .await;
    recv_json(socket).await
}

fn lines(dir: &tempfile::TempDir) -> Vec<Value> {
    let path = dir.path().join("sessions").join(format!("{SESSION}.jsonl"));
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Waits until the hub has written `count` lines; writes land after the frame is read.
async fn wait_for_lines(dir: &tempfile::TempDir, count: usize) -> Vec<Value> {
    for _ in 0..100 {
        let lines = lines(dir);
        if lines.len() >= count {
            return lines;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    lines(dir)
}

async fn http_get(address: SocketAddr, path: &str) -> (u16, String) {
    http(address, "GET", path).await
}

async fn http(address: SocketAddr, method: &str, path: &str) -> (u16, String) {
    send_request(address, method, path, "").await
}

async fn patch_name(address: SocketAddr, session: &str, body: &Value) -> (u16, String) {
    let headers = "Content-Type: application/json\r\n";
    let path = format!("/api/sessions/{session}");
    let request = format!(
        "{headers}Content-Length: {}\r\n\r\n{body}",
        body.to_string().len()
    );
    send_request(address, "PATCH", &path, &request).await
}

/// `rest` is extra header lines and the body; empty for a bodyless request.
async fn send_request(address: SocketAddr, method: &str, path: &str, rest: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let rest = if rest.is_empty() { "\r\n" } else { rest };
    let request =
        format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{rest}");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}

#[tokio::test]
async fn hello_writes_session_line_and_welcomes() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    assert_eq!(
        hello(&mut app, SESSION).await,
        json!({"t": "welcome", "lastSeq": 0})
    );

    let lines = wait_for_lines(&dir, 1).await;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["type"], "session");
    assert_eq!(lines[0]["hub"]["remoteAddress"], "127.0.0.1");
    assert!(lines[0]["hub"]["receivedAt"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn resent_events_are_stored_once_and_reconnect_resumes() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    send(
        &mut app,
        &json!({"t": "events", "events": [http_event(1, 200), http_event(2, 401)]}),
    )
    .await;
    send(
        &mut app,
        &json!({"t": "events", "events": [http_event(2, 401), http_event(3, 500)]}),
    )
    .await;
    let stored = wait_for_lines(&dir, 4).await;
    let seqs: Vec<u64> = stored
        .iter()
        .map(|line| line["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![0, 1, 2, 3]);
    drop(app);

    let mut again = connect(address, "/ingest").await;
    assert_eq!(hello(&mut again, SESSION).await["lastSeq"], 3);
    send(
        &mut again,
        &json!({"t": "events", "events": [http_event(4, 200)]}),
    )
    .await;
    assert_eq!(wait_for_lines(&dir, 5).await.len(), 5);
    let sessions_line_count = lines(&dir)
        .iter()
        .filter(|line| line["type"] == "session")
        .count();
    assert_eq!(sessions_line_count, 1);
}

#[tokio::test]
async fn events_of_another_session_or_without_envelope_are_dropped() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    let mut foreign = http_event(1, 200);
    foreign["sessionId"] = json!("someone-else");
    let no_seq = json!({"v": 1, "type": "log", "sessionId": SESSION});
    let future_type = json!({"v": 1, "id": format!("{SESSION}.2"), "sessionId": SESSION,
        "seq": 2, "ts": 5, "type": "nav", "route": "/home"});
    send(
        &mut app,
        &json!({"t": "events", "events": [foreign, no_seq, future_type]}),
    )
    .await;
    let stored = wait_for_lines(&dir, 2).await;
    assert_eq!(stored.len(), 2);
    assert_eq!(
        stored[1]["type"], "nav",
        "unknown types with a valid envelope are kept"
    );
}

#[tokio::test]
async fn invalid_session_id_is_refused() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    send(
        &mut app,
        &json!({"t": "hello", "session": session_line("../escape")}),
    )
    .await;
    let next = tokio::time::timeout(Duration::from_secs(5), app.next())
        .await
        .unwrap();
    assert!(
        matches!(next, None | Some(Ok(Message::Close(_)) | Err(_))),
        "got {next:?}"
    );
    assert!(!dir.path().join("escape.jsonl").exists());
    assert!(std::fs::read_dir(dir.path().join("sessions")).is_err());
}

#[tokio::test]
async fn events_before_hello_close_the_connection() {
    let (address, _dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    send(
        &mut app,
        &json!({"t": "events", "events": [http_event(1, 200)]}),
    )
    .await;
    let next = tokio::time::timeout(Duration::from_secs(5), app.next())
        .await
        .unwrap();
    assert!(
        matches!(next, None | Some(Ok(Message::Close(_)) | Err(_))),
        "got {next:?}"
    );
}

#[tokio::test]
async fn live_feed_and_read_api() {
    let (address, _dir) = start_hub().await;
    let mut ui = connect(address, "/live").await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    assert_eq!(
        recv_json(&mut ui).await,
        json!({"t": "session", "sessionId": SESSION})
    );
    send(
        &mut app,
        &json!({"t": "events", "events": [http_event(1, 401)]}),
    )
    .await;
    let pushed = recv_json(&mut ui).await;
    assert_eq!(pushed["t"], "events");
    assert_eq!(pushed["events"][0]["id"], format!("{SESSION}.1"));

    let (status, body) = http_get(address, "/api/sessions").await;
    assert_eq!(status, 200);
    let sessions: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sessions[0]["id"], SESSION);
    assert_eq!(sessions[0]["events"], 1);
    assert_eq!(sessions[0]["app"], "demo-app");

    let (status, body) = http_get(address, &format!("/api/events/{SESSION}.1")).await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["response"]["status"],
        401
    );

    let (status, body) =
        http_get(address, &format!("/api/sessions/{SESSION}/events?limit=1")).await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let (status, _) = http_get(address, "/api/events/nope.1").await;
    assert_eq!(status, 404);
    let (status, body) = http_get(address, "/").await;
    assert_eq!(status, 200);
    assert!(body.contains("wiretrace"));
    let (status, body) = http_get(address, "/logo.svg").await;
    assert_eq!(status, 200);
    assert!(body.contains("<svg"));
    let (status, body) = http_get(address, "/api/version").await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["version"],
        env!("CARGO_PKG_VERSION")
    );
}

#[tokio::test]
async fn sessions_are_deleted_once_the_app_disconnects() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    let path = format!("/api/sessions/{SESSION}");

    assert_eq!(http(address, "DELETE", &path).await.0, 409);

    app.close(None).await.unwrap();
    let deleted = async {
        while http(address, "DELETE", &path).await.0 != 204 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), deleted)
        .await
        .expect("deleted after disconnect");
    assert!(
        !dir.path()
            .join(format!("sessions/{SESSION}.jsonl"))
            .exists()
    );
    assert_eq!(http(address, "DELETE", &path).await.0, 404);
    assert_eq!(http(address, "DELETE", "/api/sessions/..%2Fx").await.0, 404);
}

#[tokio::test]
async fn live_feed_refuses_other_origins() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let (address, _dir) = start_hub().await;
    let mut request = format!("ws://{address}/live")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "https://evil.example".parse().unwrap());
    let refused = connect_async(request).await;
    assert!(
        refused.is_err(),
        "a page on another origin must not read the live feed"
    );

    let (status, _) = http_get(address, "/api/sessions").await;
    assert_eq!(status, 200, "same machine, no Origin: allowed");
}

#[tokio::test]
async fn ingest_accepts_browser_apps_from_any_origin() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let (address, _dir) = start_hub().await;
    let mut request = format!("ws://{address}/ingest")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "http://localhost:3000".parse().unwrap());
    let (mut app, _) = connect_async(request).await.unwrap();
    assert_eq!(hello(&mut app, SESSION).await["lastSeq"], 0);
}

async fn sessions_json(address: SocketAddr) -> Value {
    let (status, body) = http_get(address, "/api/sessions").await;
    assert_eq!(status, 200);
    serde_json::from_str(&body).unwrap()
}

#[tokio::test]
async fn sessions_say_whether_their_app_is_connected() {
    let (address, _dir) = start_hub().await;
    let mut ui = connect(address, "/live").await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    assert_eq!(recv_json(&mut ui).await["t"], "session");
    assert_eq!(sessions_json(address).await[0]["live"], true);

    app.close(None).await.unwrap();
    assert_eq!(
        recv_json(&mut ui).await,
        json!({"t": "sessions"}),
        "the UI hears that the list changed"
    );
    assert_eq!(sessions_json(address).await[0]["live"], false);
}

#[tokio::test]
async fn sessions_are_renamed_beside_their_jsonl_file() {
    let (address, dir) = start_hub().await;
    let mut ui = connect(address, "/live").await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    recv_json(&mut ui).await;
    assert_eq!(sessions_json(address).await[0]["name"], Value::Null);

    let (status, body) = patch_name(address, SESSION, &json!({"name": "  checkout bug "})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"id": SESSION, "name": "checkout bug"})
    );
    assert_eq!(recv_json(&mut ui).await, json!({"t": "sessions"}));
    assert_eq!(sessions_json(address).await[0]["name"], "checkout bug");

    let meta = dir.path().join(format!("sessions/{SESSION}.meta.json"));
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&meta).unwrap()).unwrap();
    assert_eq!(stored, json!({"name": "checkout bug"}));
    let jsonl = lines(&dir);
    assert_eq!(jsonl.len(), 1, "the JSONL file is not rewritten");
    assert!(jsonl[0].get("name").is_none());

    let (status, body) = patch_name(address, SESSION, &json!({"name": ""})).await;
    assert_eq!((status, body.contains("null")), (200, true));
    assert_eq!(sessions_json(address).await[0]["name"], Value::Null);
    assert!(!meta.exists(), "clearing the name removes the meta file");
}

#[tokio::test]
async fn bad_renames_are_refused() {
    let (address, _dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;

    let long = "x".repeat(81);
    assert_eq!(
        patch_name(address, SESSION, &json!({"name": long})).await.0,
        400
    );
    assert_eq!(
        patch_name(address, SESSION, &json!({"name": "a\nb"}))
            .await
            .0,
        400
    );
    let unknown = patch_name(address, "20261208-000000-none", &json!({"name": "x"})).await;
    assert_eq!(unknown.0, 404);
    assert_eq!(
        patch_name(address, "..%2Fx", &json!({"name": "x"})).await.0,
        404
    );

    let cross_origin = "Origin: https://evil.example\r\nContent-Type: application/json\r\n";
    let body = json!({"name": "pwned"}).to_string();
    let request = format!("{cross_origin}Content-Length: {}\r\n\r\n{body}", body.len());
    let path = format!("/api/sessions/{SESSION}");
    assert_eq!(send_request(address, "PATCH", &path, &request).await.0, 403);
    assert_eq!(sessions_json(address).await[0]["name"], Value::Null);
}

#[tokio::test]
async fn deleting_a_session_removes_its_name() {
    let (address, dir) = start_hub().await;
    let mut app = connect(address, "/ingest").await;
    hello(&mut app, SESSION).await;
    assert_eq!(
        patch_name(address, SESSION, &json!({"name": "old run"}))
            .await
            .0,
        200
    );
    app.close(None).await.unwrap();

    let path = format!("/api/sessions/{SESSION}");
    let deleted = async {
        while http(address, "DELETE", &path).await.0 != 204 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), deleted)
        .await
        .expect("deleted after disconnect");
    let sessions = std::fs::read_dir(dir.path().join("sessions")).unwrap();
    assert_eq!(sessions.count(), 0, "no meta file is left behind");
}
