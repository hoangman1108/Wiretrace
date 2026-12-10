# @wiretrace/client

Dev-only SDK for [Wiretrace](https://github.com/hoangman1108/Wiretrace), a local network
inspector for mobile apps. It streams the app's `fetch`, `WebSocket`, `console` and errors to the
Wiretrace hub on your Mac. Secrets are redacted on the device before anything is sent.

## NitroUI

```bash
bun add -d @wiretrace/client
```

Add the bundler plugin last in `app.json`:

```json
"bundler": {
  "plugins": ["@wiretrace/client/nitro-plugin"]
}
```

Options: `["@wiretrace/client/nitro-plugin", { "app": "my-app", "hubPort": 8099 }]`. Restart the
dev server and reload the app.

- Production builds get nothing: the plugin only runs in development and app code never imports
  the SDK.
- No Wiretrace running? The SDK waits up to 5 s for the hub at app start, then restores every
  hook it added and stays off. Open Wiretrace and reload the app to start capturing.
- Android emulator or a hub on another machine: set `WIRETRACE_HUB_URL`
  (e.g. `ws://10.0.2.2:8099/ingest`) before starting the dev server.

Full guide: [docs/integrate-nitroui.md](https://github.com/hoangman1108/Wiretrace/blob/master/docs/integrate-nitroui.md).
