# mb-devtools

A local network inspector for Moonbase apps, readable by people and by agents. A dev-only SDK in
the app streams HTTP exchanges, WebSocket frames, console logs and errors to a hub on your Mac.
The hub stores each app run as one JSONL file and serves a live web UI; a CLI and an MCP server
query the same files.

```
app (SDK) --ws--> hub --> .devtools/sessions/<session-id>.jsonl
                   |          ^            ^
                web UI       CLI       MCP server
```

## Layout

| Path                             | What                                                           |
| -------------------------------- | -------------------------------------------------------------- |
| `crates/schema`                  | The event schema (Rust + serde), source of truth               |
| `crates/devtools`                | The `devtools` binary: hub, web UI, CLI and MCP server         |
| `crates/app`                     | `MB Devtools.app`, the macOS app (Tauri) that runs the hub     |
| `packages/client`                | `@mb-devtools/client`, the TypeScript SDK that runs in the app |
| `docs/schema.md`                 | Event format and wire protocol                                 |
| `docs/integrate-mobile-nitro.md` | Exact wiring for `mono-js/apps/mobile-nitro`                   |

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

This builds `target/release/bundle/macos/MB Devtools.app`; drag it to Applications. Opening it
starts the hub and shows the UI in its own window. Closing the window keeps the hub running
behind the menu bar icon; Quit from that icon stops it. If a hub already runs on the port (for
example `bun run hub`), the app shows that one instead of starting another. The app is not
signed, so the first launch needs right click > Open. For a quick run without bundling, use
`bun run app`.

## Run the hub from a terminal

```bash
bun run hub
```

It listens on `0.0.0.0:8099` (`--port` or `DEVTOOLS_PORT` to change), advertises
`_mbdevtools._tcp` over Bonjour, and prints:

- the UI: `http://localhost:8099`
- the LAN ingest URL for devices: `ws://<mac-ip>:8099/ingest`
- a UI link with a token, for opening the UI from another machine

Sessions go to `.devtools/sessions/` in this repo (`--dir` or `DEVTOOLS_DIR` to change).

To wire an app, see [docs/integrate-mobile-nitro.md](docs/integrate-mobile-nitro.md).

## CLI

Install the binary once so `devtools` is on your PATH:

```bash
cargo install --path crates/devtools
```

```bash
devtools sessions
```

```bash
devtools tail --type http --status '>=400'
```

```bash
devtools tail --type ws --socket <socket-id> --follow
```

```bash
devtools show <session-id>.<seq>
```

`tail` reads the latest session unless you pass `-s <session-id>`. Filters: `--type`
(`http`, `ws`, `ws.frame`, `log`, `error`, ...), `--status` (`500`, `4xx`, `>=400`, `error`,
comma for OR), `--url`, `--method`, `--level`, `--socket`, `--text`. Add `--json` for one raw
event per line. Without installing, use `bun run devtools -- <args>`.

## MCP server

Tools: `list_sessions`, `query_events` (same filters as `tail`), `get_event`. For Claude Code:

```bash
claude mcp add mb-devtools -- ~/.cargo/bin/devtools --dir ~/Documents/moonbase/mb-devtools/.devtools mcp
```

## Security model

- Redaction happens in the SDK, before anything leaves the device. Raw secrets never reach the
  hub or the JSONL files.
- `/ingest` accepts any peer, so devices on the LAN can send.
- Reads (UI, `/live`, `/api/*`) are allowed from loopback with a `localhost` Host header, or
  with the per-run token the hub prints. Cross-origin browser requests are refused, which also
  blocks DNS rebinding.
- The SDK does nothing unless the app starts it, and the app starts it only under `__DEV__`.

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
UPDATE_TS_BINDINGS=1 cargo test -p mb-devtools-schema --test ts_sync
```
