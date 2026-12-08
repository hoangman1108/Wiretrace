// Generated from crates/schema by ts-rs. Do not edit.
// Regenerate: UPDATE_TS_BINDINGS=1 cargo test -p mb-devtools-schema

export const SCHEMA_VERSION = 1
export const REDACTED = "[redacted]"

/**
 * `YYYYMMDD-HHMMSS-<4 chars>` in device local time, so sessions sort by start.
 */
export type SessionId = string;

/**
 * `<sessionId>.<seq>`, unique across sessions.
 */
export type EventId = string;

/**
 * `<sessionId>.ws<n>`, shared by every event of one socket.
 */
export type SocketId = string;

/**
 * One line of a session file.
 */
export type Event = { 
/**
 * Schema version, `1`.
 */
v: 1, id: EventId, sessionId: SessionId, 
/**
 * Monotonic per session, `0` for the session line. Assigned by the client.
 */
seq: number, 
/**
 * Epoch ms on the device clock when it happened (for `http`: request start).
 */
ts: number, } & ({ "type": "session" } & SessionInfo | { "type": "http" } & HttpExchange | { "type": "ws.connect" } & WsConnect | { "type": "ws.open" } & WsRef | { "type": "ws.frame" } & WsFrame | { "type": "ws.close" } & WsClose | { "type": "ws.error" } & WsError | { "type": "log" } & LogEntry | { "type": "error" } & ErrorReport);

/**
 * Fields every line carries.
 */
export type EventBase = { 
/**
 * Schema version, `1`.
 */
v: 1, id: EventId, sessionId: SessionId, 
/**
 * Monotonic per session, `0` for the session line. Assigned by the client.
 */
seq: number, 
/**
 * Epoch ms on the device clock when it happened (for `http`: request start).
 */
ts: number, };

export type EventKind = { "type": "session" } & SessionInfo | { "type": "http" } & HttpExchange | { "type": "ws.connect" } & WsConnect | { "type": "ws.open" } & WsRef | { "type": "ws.frame" } & WsFrame | { "type": "ws.close" } & WsClose | { "type": "ws.error" } & WsError | { "type": "log" } & LogEntry | { "type": "error" } & ErrorReport;

export type Platform = "ios" | "android" | "web";

/**
 * Line 1 of every session file.
 */
export type SessionInfo = { 
/**
 * Short app id: `mobile-nitro`, `mobile`, `www`.
 */
app: string, platform: Platform, device: DeviceInfo, build: BuildInfo, sdkVersion: string, 
/**
 * Set by the hub when it writes line 1, ignored when sent by a client.
 */
hub?: HubStamp, };

export type DeviceInfo = { 
/**
 * `iPhone16,1`, `Pixel 8`, or the browser user agent.
 */
model?: string, osVersion?: string, simulator?: boolean, };

export type BuildInfo = { 
/**
 * Marketing version, `3.12.0`.
 */
version?: string, 
/**
 * Native build number.
 */
buildNumber?: string, 
/**
 * Whatever identifies the running JS: bundle hash, OTA update id or git commit.
 */
bundle?: string, 
/**
 * `development`, `staging`, `production`.
 */
env?: string, };

export type HubStamp = { receivedAt: number, remoteAddress?: string, };

/**
 * A captured payload.
 */
export type Body = { 
/**
 * UTF-8 byte size before truncation.
 */
size: number, contentType?: string, } & ({ "kind": "json", json: unknown, } | { "kind": "text", text: string, truncated: boolean, } | { "kind": "binary" });

export type BodyContent = { "kind": "json", json: unknown, } | { "kind": "text", text: string, truncated: boolean, } | { "kind": "binary" };

/**
 * One request, written when it finishes.
 */
export type HttpExchange = { method: string, 
/**
 * Sensitive query params are [`REDACTED`].
 */
url: string, request: HttpRequest, 
/**
 * From `ts` to the response body being read, or to the failure.
 */
durationMs: number, } & ({ "response": HttpResponse } | { "error": FailureInfo });

export type HttpRequest = { headers: { [key in string]: string }, body?: Body, };

export type HttpOutcome = { "response": HttpResponse } | { "error": FailureInfo };

export type HttpResponse = { status: number, statusText?: string, headers: { [key in string]: string }, body?: Body, };

export type FailureInfo = { 
/**
 * `TypeError`, `AbortError`, `TimeoutError`.
 */
name: string, message: string, };

export type WsRef = { socketId: SocketId, url: string, };

/**
 * The app constructed a socket.
 */
export type WsConnect = { protocols?: Array<string>, socketId: SocketId, url: string, };

export type Direction = "in" | "out";

export type WsFrame = { dir: Direction, data: Body, socketId: SocketId, url: string, };

export type CloseInitiator = "client" | "remote";

export type WsClose = { initiator: CloseInitiator, code?: number, reason?: string, wasClean?: boolean, socketId: SocketId, url: string, };

export type WsError = { message: string, socketId: SocketId, url: string, };

export type LogLevel = "debug" | "log" | "info" | "warn" | "error";

export type LogEntry = { level: LogLevel, 
/**
 * The console arguments formatted into one line, truncated.
 */
message: string, 
/**
 * Raw arguments, serialized and redacted, when any was not a string.
 */
args?: unknown[], };

export type ErrorSource = "global" | "promise" | "manual";

export type ErrorReport = { name: string, message: string, stack?: string, source: ErrorSource, fatal: boolean, };

/**
 * Client to hub over `ws://<hub>:8099/ingest`, one JSON text frame each.
 */
export type ClientMessage = { "t": "hello", session: Event, } | { "t": "events", events: Array<Event>, };

/**
 * Hub to client.
 */
export type HubMessage = { "t": "welcome", lastSeq: number, };
