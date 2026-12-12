# Wiretrace

A local network inspector for mobile apps, readable by people and by agents. A dev-only SDK in
the app streams HTTP exchanges, WebSocket frames, console logs and errors to a hub on your Mac.
The hub stores each app run as one JSONL file and shows it live in a desktop app; a CLI and an
MCP server query the same files, so a coding agent can read your app's traffic too.

```
app (SDK) --ws--> hub --> .wiretrace/sessions/<session-id>.jsonl
                   |          ^            ^
              Wiretrace.app  CLI       MCP server
```

The SDK runs on NitroUI and React Native (Expo or bare, through Metro). It is written against the
standard `fetch`, `WebSocket` and `console`, so web apps are the next target.

## Layout

| Path                             | What                                                         |
| -------------------------------- | ------------------------------------------------------------ |
| `crates/schema`                  | The event schema (Rust + serde), source of truth             |
| `crates/wiretrace`               | The `wiretrace` binary: hub, web UI, CLI and MCP server      |
| `crates/app`                     | `Wiretrace.app`, the macOS app (Tauri) that runs the hub     |
| `packages/client`                | `@wiretrace/client`, the TypeScript SDK that runs in the app |
| `docs/schema.md`                 | Event format, redaction rules and wire protocol              |
| `docs/integrate-nitroui.md`      | Adding the SDK to a NitroUI app                              |
| `docs/integrate-react-native.md` | Adding the SDK to a React Native app, Expo or bare           |

## Setup

Needs Rust (stable) and Bun. Building the macOS app also needs the Tauri CLI:

```bash
cargo install tauri-cli --version 2.13.0 --locked
```

```bash
bun install
```

```bash
prek install
```

## macOS app

```bash
bun run app:build
```

This builds `target/release/bundle/macos/Wiretrace.app`; drag it to Applications. Opening it
starts the hub and shows the UI in its own window. Closing the window keeps the hub running
behind the menu bar icon; Quit from that icon stops it. If a hub already runs on the port (for
example `bun run hub`), the app shows that one instead of starting another. The app is not
signed, so the first launch needs right click > Open. For a quick run without bundling, use
`bun run app`.

## Run the hub from a terminal

```bash
bun run hub
```

It listens on `0.0.0.0:8099` (`--port` or `WIRETRACE_PORT` to change), advertises
`_wiretrace._tcp` over Bonjour, and prints:

- the UI: `http://localhost:8099`
- the LAN ingest URL for devices: `ws://<mac-ip>:8099/ingest`
- a UI link with a token, for opening the UI from another machine

Sessions go to `.wiretrace/sessions/` in this repo (`--dir` or `WIRETRACE_DIR` to change).

To add the SDK to an app, see [docs/integrate-nitroui.md](docs/integrate-nitroui.md) or
[docs/integrate-react-native.md](docs/integrate-react-native.md).

## CLI

Install the binary once so `wiretrace` is on your PATH:

```bash
cargo install --path crates/wiretrace
```

```bash
wiretrace sessions
```

```bash
wiretrace rename <session-id> "checkout bug"
```

```bash
wiretrace tail --type http --status '>=400'
```

```bash
wiretrace tail --type ws --socket <socket-id> --follow
```

```bash
wiretrace show <session-id>.<seq>
```

`tail` reads the latest session unless you pass `-s <session-id>`. Filters: `--type`
(`http`, `ws`, `ws.frame`, `log`, `error`, ...), `--status` (`500`, `4xx`, `>=400`, `error`,
comma for OR), `--url`, `--method`, `--level`, `--socket`, `--text`. Add `--json` for one raw
event per line. Without installing, use `bun run wiretrace -- <args>`.

## MCP server

Tools: `list_sessions`, `query_events` (same filters as `tail`), `get_event`. For Claude Code,
run this from the repo root:

```bash
claude mcp add wiretrace -- ~/.cargo/bin/wiretrace --dir "$PWD/.wiretrace" mcp
```

## Security model

- Redaction happens in the SDK, before anything leaves the device. Raw secrets never reach the
  hub or the JSONL files.
- `/ingest` accepts any peer, so devices on the LAN can send.
- Reads, session renames and deletes (UI, `/live`, `/api/*`) are allowed from loopback with a `localhost`
  Host header, or with the per-run token the hub prints. Cross-origin browser requests are
  refused, which also blocks DNS rebinding. `DELETE /api/sessions/<id>` refuses a session whose
  app is still connected.
- The SDK is only added to development builds; production bundles do not contain it.

## Develop

```bash
bun run test
```

```bash
bun run lint
```

```bash
bun run typecheck
```

The TS types in `packages/client/src/schema.gen.ts` are generated from `crates/schema`. After
changing the schema, regenerate them:

```bash
UPDATE_TS_BINDINGS=1 cargo test -p wiretrace-schema --test ts_sync
```
