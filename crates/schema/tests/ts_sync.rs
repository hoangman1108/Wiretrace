//! Keeps `packages/client/src/schema.gen.ts` equal to what ts-rs generates.
//! Regenerate with `UPDATE_TS_BINDINGS=1 cargo test -p mb-devtools-schema`.

use std::path::PathBuf;

use mb_devtools_schema::{
    Body, BodyContent, BuildInfo, ClientMessage, CloseInitiator, DeviceInfo, Direction,
    ErrorReport, ErrorSource, Event, EventBase, EventId, EventKind, FailureInfo, HttpExchange,
    HttpOutcome, HttpRequest, HttpResponse, HubMessage, HubStamp, LogEntry, LogLevel, Platform,
    SessionId, SessionInfo, SocketId, WsClose, WsConnect, WsError, WsFrame, WsRef,
};
use ts_rs::{Config, TS};

const HEADER: &str = "// Generated from crates/schema by ts-rs. Do not edit.\n\
// Regenerate: UPDATE_TS_BINDINGS=1 cargo test -p mb-devtools-schema\n";

fn push<T: TS>(cfg: &Config, out: &mut String) {
    out.push('\n');
    if let Some(docs) = T::docs() {
        out.push_str(&docs);
    }
    out.push_str("export ");
    out.push_str(&T::decl(cfg));
    out.push('\n');
}

fn render() -> String {
    let cfg = Config::new().with_large_int("number");
    let mut out = String::from(HEADER);
    let version = mb_devtools_schema::SCHEMA_VERSION;
    let redacted = mb_devtools_schema::REDACTED;
    out.push_str("\nexport const SCHEMA_VERSION = ");
    out.push_str(&version.to_string());
    out.push_str("\nexport const REDACTED = \"");
    out.push_str(redacted);
    out.push_str("\"\n");
    push::<SessionId>(&cfg, &mut out);
    push::<EventId>(&cfg, &mut out);
    push::<SocketId>(&cfg, &mut out);
    push::<Event>(&cfg, &mut out);
    push::<EventBase>(&cfg, &mut out);
    push::<EventKind>(&cfg, &mut out);
    push::<Platform>(&cfg, &mut out);
    push::<SessionInfo>(&cfg, &mut out);
    push::<DeviceInfo>(&cfg, &mut out);
    push::<BuildInfo>(&cfg, &mut out);
    push::<HubStamp>(&cfg, &mut out);
    push::<Body>(&cfg, &mut out);
    push::<BodyContent>(&cfg, &mut out);
    push::<HttpExchange>(&cfg, &mut out);
    push::<HttpRequest>(&cfg, &mut out);
    push::<HttpOutcome>(&cfg, &mut out);
    push::<HttpResponse>(&cfg, &mut out);
    push::<FailureInfo>(&cfg, &mut out);
    push::<WsRef>(&cfg, &mut out);
    push::<WsConnect>(&cfg, &mut out);
    push::<Direction>(&cfg, &mut out);
    push::<WsFrame>(&cfg, &mut out);
    push::<CloseInitiator>(&cfg, &mut out);
    push::<WsClose>(&cfg, &mut out);
    push::<WsError>(&cfg, &mut out);
    push::<LogLevel>(&cfg, &mut out);
    push::<LogEntry>(&cfg, &mut out);
    push::<ErrorSource>(&cfg, &mut out);
    push::<ErrorReport>(&cfg, &mut out);
    push::<ClientMessage>(&cfg, &mut out);
    push::<HubMessage>(&cfg, &mut out);
    out
}

#[test]
fn ts_bindings_are_in_sync() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/client/src/schema.gen.ts");
    let expected = render();
    if std::env::var_os("UPDATE_TS_BINDINGS").is_some() {
        std::fs::write(&path, &expected).expect("write schema.gen.ts");
        return;
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "{} is out of date with crates/schema. \
         Run: UPDATE_TS_BINDINGS=1 cargo test -p mb-devtools-schema",
        path.display()
    );
}
