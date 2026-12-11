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

## React Native

Expo or bare, anything bundled by Metro. Wrap the export of `metro.config.js`:

```js
const { getDefaultConfig } = require("expo/metro-config")
const { withWiretrace } = require("@wiretrace/client/metro")

module.exports = withWiretrace(getDefaultConfig(__dirname))
```

Options: `withWiretrace(config, { app: "my-app", hubPort: 8099 })`. Restart Metro and reload the
app.

- App code never imports the SDK. It starts before the app's entry in development bundles for
  iOS and Android; production and web bundles do not contain it.
- It captures `fetch`, `WebSocket`, `console` and uncaught errors. `XMLHttpRequest` is not
  captured: give axios `adapter: "fetch"` to see its requests.
- To keep it off the app's repository, `require` the SDK from a Wiretrace checkout and keep the
  Metro change local; the guide shows how for Expo and bare React Native.

Full guide: [docs/integrate-react-native.md](https://github.com/hoangman1108/Wiretrace/blob/master/docs/integrate-react-native.md).
