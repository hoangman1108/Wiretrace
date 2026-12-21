<p align="center">
  <img src="docs/images/cat-walk.gif" width="600" alt="A chubby pixel cat walks along a green wire and hops over the pulse running through it.">
</p>

<h1 align="center">Wiretrace</h1>

<p align="center">
  <b>See every request your mobile app makes. So can your coding agent.</b><br>
  HTTP, WebSocket frames, logs and errors, streamed from the app to your Mac and kept as plain files.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-app-000?logo=apple&logoColor=white" alt="macOS app">
  <img src="https://img.shields.io/badge/Rust-2024-DEA584?logo=rust&logoColor=white" alt="Rust 2024">
  <img src="https://img.shields.io/badge/React_Native-Expo_%7C_bare-61DAFB?logo=react&logoColor=white" alt="React Native, Expo or bare">
  <img src="https://img.shields.io/badge/MCP-server-D97757" alt="MCP server">
  <img src="https://img.shields.io/badge/license-MIT-3DA639" alt="MIT license">
</p>

<p align="center">
  <img src="docs/images/live.gif" width="960" alt="The Wiretrace window while coffee-app runs on iOS: HTTP requests, WebSocket frames, logs and an error arrive one by one in the list, next to a sidebar with one pixel cat per session. A POST to /v1/orders that returned 422 gets selected, and the right side shows its JSON response body.">
</p>

Wiretrace is a local network inspector for mobile apps. A dev-only SDK in the app streams what
the app does to a hub on your Mac. The hub shows it live in a desktop app and writes each app
run to one JSONL file. A CLI and an MCP server read the same files, so when you ask a coding
agent why checkout fails, it can look at the 422 itself.

<p align="center">
  <img src="docs/images/flow.svg" width="960" alt="The SDK in the app sends events over a WebSocket to the hub on your Mac. The hub appends them to one JSONL file per session and shows them live in Wiretrace.app. The CLI and the MCP server read the same files.">
</p>

The SDK runs on NitroUI and React Native (Expo or bare, through Metro). It is written against the
standard `fetch`, `WebSocket` and `console`, so web apps are the next target.

## Everything in one timeline

Requests, socket frames, `console` output and uncaught errors share one list, in the order they
happened on the device. The warning the app logged sits right under the request that caused it.

- Click a row for the response, request, headers and the raw event. <kbd>j</kbd> and
  <kbd>k</kbd> move through the list.
- The bar in the `ms` column is on a log scale: it turns yellow at 1 s and red at 3 s.
- **Copy as cURL** replays a request from a terminal. **Copy CLI** gives the `wiretrace show`
  command for that event, to paste to an agent.
- Reload the app and the window follows the new session. Name a session with the pencil button;
  the CLI and the MCP server show the same name.
- **Settings** has light, dark and gradient themes, and the UI in English or Vietnamese.

## A cat for every session

Each session in the sidebar has its own cat, so you can tell how an app is doing without opening
it. Collapse the sidebar and only the cats stay. A bigger one fills the detail pane until you pick
an event, and it also tells you when the window has lost the hub.

<table>
  <tr>
    <td width="20%" align="center" valign="top">
      <img src="docs/images/cat-running.gif" width="120" alt="The cat trots."><br>
      <b>Running</b><br>Events are coming in
    </td>
    <td width="20%" align="center" valign="top">
      <img src="docs/images/cat-awake.gif" width="120" alt="The cat stands and sways its tail."><br>
      <b>Waiting</b><br>App connected, nothing new
    </td>
    <td width="20%" align="center" valign="top">
      <img src="docs/images/cat-startled.gif" width="120" alt="The cat jumps, wide-eyed, with a red exclamation mark."><br>
      <b>Startled</b><br>An error or a 5xx
    </td>
    <td width="20%" align="center" valign="top">
      <img src="docs/images/cat-asleep.gif" width="120" alt="The cat sleeps curled up."><br>
      <b>Asleep</b><br>The app is gone
    </td>
    <td width="20%" align="center" valign="top">
      <img src="docs/images/cat-lost.gif" width="120" alt="The cat looks around with a question mark."><br>
      <b>Lost</b><br>The window lost the hub
    </td>
  </tr>
</table>

## Find the one that failed

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/ui-status-filter.png" alt="The status filter set to >=400, error: only the 422 and a timed-out request are left. The Headers tab shows the authorization header as [redacted].">
      <p><b>Filter</b> by type, by status (<code>>=400</code>, <code>4xx</code>,
      <code>error</code>, comma for OR) or by any text in the URL, message or body. The CLI
      takes the same status grammar.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/ui-websocket.png" alt="The WS filter with one stream muted: a chip reads channel=queue type=update, 6 hidden. A frame on the orders channel is selected, with its JSON and the whole socket's timeline under it.">
      <p><b>WebSocket</b> frames come with the timeline of their socket. A stream that floods
      the list can be muted as a whole with <b>Mute frames like this</b>; the chip counts what
      it hides and brings it back with a click.</p>
    </td>
  </tr>
</table>

## Your agent reads it too

Sessions are plain JSONL on disk, and every event has an id. The CLI prints them the way an
agent wants to read them:

```console
$ wiretrace sessions
20261218-221631-k3f9  coffee-app     ios      iPhone 17 Pro  3.12.0   29 events

$ wiretrace tail --type http --status '>=400,error'
20261218-221631-k3f9.17  +6.189s  http        POST 422 319ms https://api.example.com/v1/orders
20261218-221631-k3f9.23  +11.845s  http        GET ERR TimeoutError 5001ms https://api.example.com/v1/orders/ord_5531/receipt

$ wiretrace tail --type ws.frame --text orders
20261218-221631-k3f9.8  +0.694s  ws.frame    -> {"op":"subscribe","channel":"orders","user":"usr_204"}
20261218-221631-k3f9.21  +9.745s  ws.frame    <- {"channel":"orders","type":"created","order":"ord_5531","status":"accepted"}
20261218-221631-k3f9.24  +17.045s  ws.frame    <- {"channel":"orders","type":"status","order":"ord_5531","status":"preparing"}
20261218-221631-k3f9.28  +21.545s  ws.frame    <- {"channel":"orders","type":"status","order":"ord_5531","status":"ready"}
```

`wiretrace show <session-id>.<seq>` prints one event in full. The MCP server gives an agent the
same reach with three tools: `list_sessions`, `query_events` (the filters of `tail`) and
`get_event`. For Claude Code:

```bash
claude mcp add wiretrace -- ~/.cargo/bin/wiretrace mcp
```

An agent with a shell does not need the MCP server. It can run the CLI, and with `--json` it
can cut each event down to the fields it needs before reading them:

```bash
wiretrace tail --type http --status '>=400,error' --json | jq -c '{id, method, url, status: .response.status}'
```

An agent will not look for a CLI it has not heard of, so tell it once in your project's
`CLAUDE.md` or `AGENTS.md`:

```markdown
## Debugging with wiretrace

Wiretrace records the app's HTTP calls, WebSocket frames, logs and errors. Read them with
the `wiretrace` CLI, from any directory:

- `wiretrace sessions` lists sessions, most recent first.
- `wiretrace tail` prints the latest session; `-s <session-id>` picks another.
  Filters: `--type`, `--status`, `--url`, `--method`, `--level`, `--socket`, `--text`.
- `wiretrace show <session-id>.<seq>` prints one event in full.
- Add `--json` to `sessions` or `tail` and pipe through `jq` to keep only the fields you need.
```

## Secrets stay on the device

Redaction happens in the SDK, before anything leaves the app. `authorization`, cookies, tokens,
passwords and the like are stored as `"[redacted]"`, in headers, URLs, JSON bodies, socket
frames and log arguments. Raw secrets never reach the hub or the JSONL files, so a session is
safe to hand to an agent. [docs/schema.md](docs/schema.md#redaction) has the exact rules and the
options to add or keep keys.

The SDK is only added to development builds. Production bundles do not contain it.

## Quick start

On an Apple silicon Mac, download the DMG from the
[latest release](https://github.com/hoangman1108/Wiretrace/releases/latest) and drag Wiretrace to
Applications. The app is not notarized, so macOS blocks the first launch: open it once, then go to
System Settings > Privacy & Security and click Open Anyway. Opening it starts the hub and shows
the UI in its own window.

Wiretrace looks for a new version when it starts and every hour after that. When there is one, a
notice and an "Update to <version>" button show up; click either to install it and restart.
Settings, the app menu and the menu bar icon can check right away. Version 0.1.0 cannot
update itself; download the DMG once more to move off it.

To build it yourself you need Rust (stable) and [Bun](https://bun.sh), plus the Tauri CLI:

```bash
cargo install tauri-cli --version 2.13.0 --locked
```

```bash
bun install
```

```bash
bun run app:build
```

This builds `target/release/bundle/macos/Wiretrace.app` and a DMG in `target/release/bundle/dmg/`.
For a quick run without bundling, use `bun run app`.

Then add the SDK to your app. App code is not touched; the change is a few lines of bundler config:

| App | Guide |
| --- | --- |
| React Native, Expo or bare | [docs/integrate-react-native.md](docs/integrate-react-native.md) |
| NitroUI | [docs/integrate-nitroui.md](docs/integrate-nitroui.md) |

Reload the app and its session shows up in the window.

To use the CLI and the MCP server, put `wiretrace` on your PATH:

```bash
cargo install --path crates/wiretrace
```

## CLI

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

`tail` reads the latest session unless you pass `-s <session-id>`.

| Filter | Values |
| --- | --- |
| `--type` | `http`, `ws`, `ws.frame`, `log`, `error`, ... |
| `--status` | `500`, `4xx`, `>=400`, `error`, comma for OR |
| `--url`, `--method`, `--level`, `--socket`, `--text` | Text to match |
| `--json` | One raw event per line |

Without installing, use `bun run wiretrace -- <args>`.

<details>
<summary><b>Run the hub without the app</b></summary>

```bash
bun run hub
```

It listens on `0.0.0.0:8099` (`--port` or `WIRETRACE_PORT` to change), advertises
`_wiretrace._tcp` over Bonjour, and prints:

- the UI: `http://localhost:8099`
- the LAN ingest URL for devices: `ws://<mac-ip>:8099/ingest`
- a UI link with a token, for opening the UI from another machine

Sessions go to `~/.wiretrace/sessions/` (`--dir` or `WIRETRACE_DIR` to change).

</details>

<details>
<summary><b>Menu bar and a hub that is already running</b></summary>

Closing the window keeps the hub running behind the menu bar icon; Quit from that icon stops
it. If a hub already runs on the port (for example `bun run hub`), the app shows that one
instead of starting another.

</details>

<details>
<summary><b>Release a new version</b></summary>

Raise `version` in `Cargo.toml`, merge it, then run this from a clean checkout of `master`:

```bash
scripts/release.sh
```

It uploads a draft release with the DMG, the signed update and `latest.json`. Installed apps see
the update once the draft is published. The update is signed with `~/.tauri/wiretrace.key`; if that
key is lost, installed apps cannot update anymore, so keep a backup.

</details>

<details>
<summary><b>Security model</b></summary>

- Redaction happens in the SDK, before anything leaves the device. Raw secrets never reach the
  hub or the JSONL files.
- `/ingest` accepts any peer, so devices on the LAN can send.
- Reads, session renames and deletes (UI, `/live`, `/api/*`) are allowed from loopback with a
  `localhost` Host header, or with the per-run token the hub prints. Cross-origin browser
  requests are refused, which also blocks DNS rebinding. `DELETE /api/sessions/<id>` refuses a
  session whose app is still connected.
- The SDK is only added to development builds; production bundles do not contain it.

</details>

<details>
<summary><b>Repository layout</b></summary>

| Path                             | What                                                         |
| -------------------------------- | ------------------------------------------------------------ |
| `crates/schema`                  | The event schema (Rust + serde), source of truth             |
| `crates/wiretrace`               | The `wiretrace` binary: hub, web UI, CLI and MCP server      |
| `crates/app`                     | `Wiretrace.app`, the macOS app (Tauri) that runs the hub     |
| `packages/client`                | `@wiretrace/client`, the TypeScript SDK that runs in the app |
| `docs/schema.md`                 | Event format, redaction rules and wire protocol              |
| `docs/integrate-nitroui.md`      | Adding the SDK to a NitroUI app                              |
| `docs/integrate-react-native.md` | Adding the SDK to a React Native app, Expo or bare           |

</details>

## Development

```bash
prek install
```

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

The screenshots and the recording in `docs/images` show a made-up session; none of it is real
traffic.

## License

[MIT](LICENSE)
