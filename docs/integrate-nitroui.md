# Adding Wiretrace to a NitroUI app

Two changes in the app, no app code touched. The SDK ships a NitroUI bundler plugin that does the
wiring in development builds and adds nothing to production builds.

## 1. Add the SDK

```bash
bun add -d @wiretrace/client
```

To try an unpublished SDK change, install from a local checkout instead:
`bun add -d @wiretrace/client@file:/path/to/wiretrace/packages/client`. Bun copies the package, so
run `bun install` in the app again after each change.

## 2. Register the plugin

In the app's `app.json`, add the plugin last in `bundler.plugins`:

```json
"bundler": {
  "plugins": [
    "./bundler/your-other-plugin.ts",
    "@wiretrace/client/nitro-plugin"
  ]
}
```

Options go in the usual pair form, `["@wiretrace/client/nitro-plugin", { "app": "my-app", "hubPort": 8099 }]`.
The app name defaults to the app folder's name.

Restart the dev server (plugins load when it starts) and reload the app. Traffic shows up in
Wiretrace.

## Only on your machine

Skip step 1 and list the plugin by its path in a Wiretrace checkout. Nothing gets installed in
the app, and the SDK's `nitro-networking` and `nitro-ui-dev` imports resolve to the app's copies.

```json
["/path/to/Wiretrace/packages/client/src/nitro/plugin.ts", { "app": "my-app" }]
```

Then tell git to ignore the edit:

```bash
git update-index --skip-worktree app.json
```

Undo it with `git update-index --no-skip-worktree app.json` before pulling a change to that file.

## What the plugin does

In development builds only:

| Traffic                                 | How it is captured                                            |
| --------------------------------------- | ------------------------------------------------------------- |
| `fetch`, and axios with a fetch adapter | the SDK wraps `globalThis.fetch`                              |
| `WebSocket` from `nitro-networking`     | the app's import resolves to a copy whose `WebSocket` reports |
| `console.*`                             | the SDK wraps `console`                                       |

- It prepends the SDK's start module to the app entry, on the entry's first line, so the SDK
  starts before any app code and the entry's line numbers stay the same.
- It resolves the app's `nitro-networking` imports to `src/nitro/networking.ts` in the SDK, which
  re-exports the module with a reporting `WebSocket`. The SDK's own hub connection uses the real
  class, so it never reports itself.
- In production builds the plugin returns nothing: the SDK is not in the bundle.

NitroUI has no global error hook, so errors show up through the app's own `console.error` calls.
App code never imports the SDK; that is what keeps it out of production bundles.

## How the app finds the hub

`DevBundles.getServerURL()` is the dev server URL the app found over Bonjour, so its host is the
Mac running both the dev server and the hub. That works for the iOS simulator and a device on the
same Wi-Fi. Set `WIRETRACE_HUB_URL` before starting the dev server when it does not fit, for
example the Android emulator (`ws://10.0.2.2:8099/ingest`) or a hub on another machine.

When no hub answers within 5 s of app start, the SDK restores `fetch`, `console` and the error
handlers, stops connecting and logs one line saying so; the app runs as if the SDK were not
installed. Open Wiretrace and reload the app to capture again. Once connected, a lost hub is
retried: the SDK keeps the newest 2000 events in memory and resends them when the hub is back.

## Things to know

- **Redaction** happens on the device before anything is sent; the rules are in
  [schema.md](schema.md#redaction).
- **Bodies** are capped at 64 KB (HTTP) and 16 KB (WS frames) and marked truncated. Binary
  content types are recorded by size only.
- **Nitro WebSocket listeners.** A Nitro socket buffers messages until its first listener and
  drops them while it has none. The wrapper adds its listeners right after construction, so no
  message is lost or delivered twice.
- **Device info** is not filled in by the plugin; sessions show the app and platform only.

## Reading the traffic

- Humans: the Wiretrace app, or `http://localhost:8099`.
- CLI: `wiretrace tail --type http --status '>=400'`, `wiretrace show <event-id>`.
- Agents: add the MCP server (see the README) and use `query_events` / `get_event`.
