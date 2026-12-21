# Event schema (v1)

The source of truth is the Rust crate [`crates/schema`](../crates/schema/src/lib.rs) (serde). The TypeScript types the client SDK uses, [`packages/client/src/schema.gen.ts`](../packages/client/src/schema.gen.ts), are generated from it with ts-rs; the `ts_bindings_are_in_sync` test fails when they drift. Regenerate with `UPDATE_TS_BINDINGS=1 cargo test -p wiretrace-schema`. This page explains the format.

## Storage

- One session = one JS runtime launch of one app (a JS reload starts a new session).
- Each session is one file: `~/.wiretrace/sessions/<sessionId>.jsonl`.
- Line 1 is the `session` event. Every other line is one event, in `seq` order.
- `sessionId` is `YYYYMMDD-HHMMSS-<4 random chars>` in device local time, so `ls` sorts sessions by start.
- Event `id` is `<sessionId>.<seq>`, unique across sessions. The CLI and MCP take this id.
- A session the user named also has `~/.wiretrace/sessions/<sessionId>.meta.json`, `{"name": "..."}`. The JSONL file is never rewritten; a session without a meta file has no name.

## Common fields

| Field       | Meaning                                                                                        |
| ----------- | ---------------------------------------------------------------------------------------------- |
| `v`         | Schema version, `1`                                                                            |
| `id`        | `<sessionId>.<seq>`                                                                            |
| `sessionId` | Session the event belongs to                                                                   |
| `seq`       | Monotonic per session, `0` is the `session` event                                              |
| `ts`        | Epoch ms on the device clock when it happened (for `http`: request start)                      |
| `type`      | `session`, `http`, `ws.connect`, `ws.open`, `ws.frame`, `ws.close`, `ws.error`, `log`, `error` |

## Event types

- `session`: `app`, `platform` (`ios` / `android` / `web`), `device` (`model`, `osVersion`, `simulator`), `build` (`version`, `buildNumber`, `bundle`, `env`), `sdkVersion`. The hub adds `hub.receivedAt` and `hub.remoteAddress`.
- `http`: one event per request, written when it finishes. `method`, `url`, `request { headers, body }`, then exactly one of `response { status, statusText, headers, body }` or `error { name, message }` (network error, abort, timeout), and `durationMs` (float).
- `ws.*`: every event of one socket shares `socketId` and `url`.
  - `ws.connect` (`protocols`): the app constructed the socket.
  - `ws.open`.
  - `ws.frame`: `dir` (`in` / `out`), `data` (a Body).
  - `ws.close`: `code`, `reason`, `wasClean`, `initiator` (`client` / `remote`).
  - `ws.error`: `message`.
- `log`: `level` (`debug` / `log` / `info` / `warn` / `error`), `message` (args formatted to one line), `args` (raw args when not all strings).
- `error`: `name`, `message`, `stack`, `source` (`global` / `promise` / `manual`), `fatal`.

## Body

```ts
{ size: number, contentType?: string } & (
  | { kind: "json", json: unknown }                    // complete JSON, parsed and redacted
  | { kind: "text", text: string, truncated: boolean } // other text, or JSON cut at the limit
  | { kind: "binary" }                                 // ArrayBuffer, Blob, FormData: size only
)
```

- `size` is the UTF-8 byte size before truncation.
- Text over the limit (default 64 KB for HTTP, 16 KB for WS frames) is cut and `truncated: true`.
- `kind: "json"` is what lets `wiretrace tail`, `wiretrace show` and the MCP filter on body fields.

## Redaction

Done on the device, before anything leaves the app. Values are replaced with `"[redacted]"`.

- Headers: `authorization`, `cookie`, `set-cookie`, `proxy-authorization`, `x-api-key`, and any header whose name contains `token`, `secret` or `session`.
- URL query params and JSON keys (any depth, in HTTP bodies, WS frames and log args). A key is split into lower-case segments on `_`, `-`, `.` and camelCase boundaries (`refreshToken` and `refresh_token` are both `refresh`, `token`), and is redacted when:
  - its last segment ends with `token` or `session`, which also covers one-word keys such as `authtoken`: `token`, `access_token`, `refreshToken`, `fcm_token`, `id_token`, `csrf_token`, `session`, `two_fa_session`, `face_session`, `otpSession`. Keys where it is not last or is plural are kept: `token_symbol`, `token_id`, `token_value`, `tokenName`, `tokens`, `sessionId`;
  - its joined segments contain `secret`, `password`, `passcode`, `authorization`, `cookie`, `signature`, `privatekey` or `mnemonic`;
  - its joined segments equal `otp`, `pin`, `seed`, `jwt` or `apikey`.
- Built-in allow list: `base_token` and `quote_token` are asset names, not credentials, and are kept.
- SDK options: `redactKeys` adds key names to redact, `allowKeys` adds names to keep. Names are matched by their joined segments, and `redactKeys` wins when a name is in both.
- Example: the app socket's `{ "op": "auth", "data": { "access_token": "bearer ..." } }` is stored as `{ "op": "auth", "data": { "access_token": "[redacted]" } }`.
- Only app payload is redacted. Envelope fields such as `sessionId` and the hub's own fields are never touched.

## Wire protocol (app to hub)

WebSocket `ws://<hub-host>:8099/ingest`, JSON text frames.

1. Client sends `{ "t": "hello", "session": <session event> }` on every (re)connect.
2. Hub replies `{ "t": "welcome", "lastSeq": n }`, the highest seq it stored for that session. On the first hello the hub writes the session line, so `n` is `0` for a new session.
3. Client drops buffered events with `seq <= lastSeq` and sends the rest as `{ "t": "events", "events": [...] }` batches.

The hub ignores any `seq` it has already written, so resending after a reconnect never duplicates lines. While disconnected the client keeps the newest events in a ring buffer (default 2000) and drops the oldest.

## Versioning

Within `v: 1` fields are only added, never renamed or removed, and serde ignores unknown fields. A new event `type` is also additive: the hub stores any line with a valid envelope (`v`, `id`, `sessionId`, `seq`, `ts`, `type`) as is, and the CLI and MCP show a type they do not know as raw JSON instead of failing. A breaking change bumps `v`.

## Example lines

Kept in [`crates/schema/tests/round_trip.rs`](../crates/schema/tests/round_trip.rs), which checks they parse and serialize back unchanged.

```jsonl
{"v":1,"id":"20261208-142233-k3f9.0","sessionId":"20261208-142233-k3f9","seq":0,"ts":1765178553000,"type":"session","app":"demo-app","platform":"ios","device":{"model":"iPhone16,1","osVersion":"18.2","simulator":true},"build":{"version":"3.12.0","buildNumber":"412","env":"staging"},"sdkVersion":"0.1.0","hub":{"receivedAt":1765178553120,"remoteAddress":"192.168.1.23"}}
{"v":1,"id":"20261208-142233-k3f9.7","sessionId":"20261208-142233-k3f9","seq":7,"ts":1765178554210,"type":"http","method":"GET","url":"https://api.example.com/v1/me","request":{"headers":{"authorization":"[redacted]"}},"response":{"status":401,"headers":{"content-type":"application/json"},"body":{"size":26,"contentType":"application/json","kind":"json","json":{"error":"unauthorized"}}},"durationMs":182.4}
{"v":1,"id":"20261208-142233-k3f9.8","sessionId":"20261208-142233-k3f9","seq":8,"ts":1765178554300,"type":"ws.frame","socketId":"20261208-142233-k3f9.ws1","url":"wss://ws.example.com","dir":"out","data":{"size":64,"kind":"json","json":{"op":"auth","data":{"access_token":"[redacted]"}}}}
{"v":1,"id":"20261208-142233-k3f9.9","sessionId":"20261208-142233-k3f9","seq":9,"ts":1765178555000,"type":"http","method":"POST","url":"https://api.example.com/v1/orders","request":{"headers":{},"body":{"size":70000,"kind":"text","text":"...","truncated":true}},"error":{"name":"TimeoutError","message":"timeout of 15000ms exceeded"},"durationMs":15001.0}
```
