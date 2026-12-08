# Wiring mb-devtools into `apps/mobile-nitro`

Two changes in `mono-js/apps/mobile-nitro`, no app code touched. The SDK ships a NitroUI bundler
plugin that does the wiring in development builds and adds nothing to production builds.

## 1. Add the SDK

This assumes `mb-devtools` and `mono-js` are siblings in `~/Documents/moonbase`.

```bash
cd ~/Documents/moonbase/mono-js/apps/mobile-nitro && bun add -d @mb-devtools/client@file:../../../mb-devtools/packages/client
```

Bun copies the package, so run `bun install` in mono-js again after changing the SDK.

## 2. Register the plugin

In `app.json`, add the plugin last in `bundler.plugins`:

```json
"bundler": {
  "plugins": [
    "./bundler/path-aliases.ts",
    "./bundler/app-env.ts",
    "./bundler/axios-browser.ts",
    "./bundler/import-meta-env.ts",
    "@mb-devtools/client/nitro-plugin"
  ]
}
```

Options go in the usual pair form, `["@mb-devtools/client/nitro-plugin", { "app": "moonbase", "hubPort": 8099 }]`.
The app name defaults to the app folder's name.

Restart `bun run start` (plugins load when the dev server starts) and reload the app. Traffic shows
up in MB Devtools.

## What the plugin does

In development builds only:

| Traffic                                            | How it is captured                                                           |
| -------------------------------------------------- | ---------------------------------------------------------------------------- |
| axios, `remote-config.ts`, the Datadog HTTP client | the SDK wraps `globalThis.fetch`                                             |
| `app-socket.ts`, `oracle-socket.ts`                | their `nitro-networking` import resolves to a copy whose `WebSocket` reports |
| `console.*`, including `reportError` in dev builds | the SDK wraps `console`                                                      |

- It prepends the SDK's start module to the app entry, on the entry's first line, so the SDK
  starts before any app code and the entry's line numbers stay the same.
- It resolves the app's `nitro-networking` imports to `src/nitro/networking.ts` in the SDK, which
  re-exports the module with a reporting `WebSocket`. The SDK's own hub connection uses the real
  class, so it never reports itself.
- In production builds the plugin returns nothing: the SDK is not in the bundle.

## How the app finds the hub

`DevBundles.getServerURL()` is the dev server URL the app found over Bonjour, so its host is the
Mac running both the dev server and the hub. That works for the iOS simulator and a device on the
same Wi-Fi. Set `MB_DEVTOOLS_HUB_URL` before `bun run start` when it does not fit, for example the
Android emulator (`ws://10.0.2.2:8099/ingest`) or a hub on another machine.

## Things to know

- **Redaction** happens on the device before anything is sent; the rules are in
  [schema.md](schema.md#redaction).
- **Bodies** are capped at 64 KB (HTTP) and 16 KB (WS frames) and marked truncated. Binary
  content types are recorded by size only.
- **Nitro WebSocket listeners.** A Nitro socket buffers messages until its first listener and
  drops them while it has none. The wrapper adds its listeners right after construction, so no
  message is lost or delivered twice.
- **Offline.** While the hub is unreachable the SDK keeps the newest 2000 events and sends them
  after it reconnects.
- **Device info** is not filled in by the plugin; sessions show the app and platform only.

## Reading the traffic

- Humans: the MB Devtools app, or `http://localhost:8099`.
- CLI: `devtools tail --type http --status '>=400'`, `devtools show <event-id>`.
- Agents: add the MCP server (see the README) and use `query_events` / `get_event`.
