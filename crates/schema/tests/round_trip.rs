//! The example lines in docs/schema.md parse and serialize back unchanged.

use mb_devtools_schema::{BodyContent, Event, EventKind, HttpOutcome};
use serde_json::Value;

const LINES: [&str; 4] = [
    r#"{"v":1,"id":"20261208-142233-k3f9.0","sessionId":"20261208-142233-k3f9","seq":0,"ts":1765178553000,"type":"session","app":"mobile-nitro","platform":"ios","device":{"model":"iPhone16,1","osVersion":"18.2","simulator":true},"build":{"version":"3.12.0","buildNumber":"412","env":"staging"},"sdkVersion":"0.1.0","hub":{"receivedAt":1765178553120,"remoteAddress":"192.168.1.23"}}"#,
    r#"{"v":1,"id":"20261208-142233-k3f9.7","sessionId":"20261208-142233-k3f9","seq":7,"ts":1765178554210,"type":"http","method":"GET","url":"https://api.example.com/v1/me","request":{"headers":{"authorization":"[redacted]"}},"response":{"status":401,"headers":{"content-type":"application/json"},"body":{"size":26,"contentType":"application/json","kind":"json","json":{"error":"unauthorized"}}},"durationMs":182.4}"#,
    r#"{"v":1,"id":"20261208-142233-k3f9.8","sessionId":"20261208-142233-k3f9","seq":8,"ts":1765178554300,"type":"ws.frame","socketId":"20261208-142233-k3f9.ws1","url":"wss://ws.example.com","dir":"out","data":{"size":64,"kind":"json","json":{"op":"auth","data":{"access_token":"[redacted]"}}}}"#,
    r#"{"v":1,"id":"20261208-142233-k3f9.9","sessionId":"20261208-142233-k3f9","seq":9,"ts":1765178555000,"type":"http","method":"POST","url":"https://api.example.com/v1/orders","request":{"headers":{},"body":{"size":70000,"kind":"text","text":"...","truncated":true}},"error":{"name":"TimeoutError","message":"timeout of 15000ms exceeded"},"durationMs":15001.0}"#,
];

#[test]
fn example_lines_round_trip() {
    for line in LINES {
        let event: Event = serde_json::from_str(line).expect(line);
        let back = serde_json::to_value(&event).expect("serialize");
        let original: Value = serde_json::from_str(line).expect("json");
        assert_eq!(back, original, "round trip changed {line}");
    }
}

#[test]
fn http_outcome_and_body_kind_are_typed() {
    let event: Event = serde_json::from_str(LINES[1]).expect("parse");
    let EventKind::Http(http) = event.kind else {
        panic!("expected http, got {:?}", event.kind);
    };
    let HttpOutcome::Response(response) = http.outcome else {
        panic!("expected a response");
    };
    assert_eq!(response.status, 401);
    let body = response.body.expect("body");
    let BodyContent::Json { json } = body.content else {
        panic!("expected json body");
    };
    assert_eq!(json["error"], "unauthorized");
}

#[test]
fn unknown_type_is_rejected() {
    let line = r#"{"v":1,"id":"s.1","sessionId":"s","seq":1,"ts":0,"type":"nav"}"#;
    assert!(serde_json::from_str::<Event>(line).is_err());
}
