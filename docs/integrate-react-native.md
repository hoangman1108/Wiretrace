# Adding Wiretrace to a React Native app

Works with Expo and bare React Native, anything bundled by Metro. App code is not touched: the
SDK hooks into Metro and starts before the app's entry, in development bundles for iOS and
Android only. Production and web bundles get nothing.

There are two ways to set it up:

- **For the whole team:** add the SDK as a dev dependency and wrap the committed Metro config.
- **Only on your machine:** load the SDK from a Wiretrace checkout and keep the Metro change out
  of git. The app's `package.json`, lockfile and code stay as they are.

## For the whole team

```bash
npm install -D @wiretrace/client
```

Wrap the export of `metro.config.js`:

```js
const { getDefaultConfig } = require("expo/metro-config")
const { withWiretrace } = require("@wiretrace/client/metro")

module.exports = withWiretrace(getDefaultConfig(__dirname))
```

Bare React Native uses `@react-native/metro-config` the same way: wrap whatever the file exports
today. Restart Metro and reload the app.

## Only on your machine

Point `require` at the checkout instead of a package. Nothing needs to be installed in the app.

```js
const { withWiretrace } = require("/path/to/Wiretrace/packages/client/src/metro/index.cjs")
```

Then keep the change out of git. How depends on how Metro is started.

**Bare React Native** (`react-native start`) takes a config path, so no tracked file changes.
Create `metro.wiretrace.config.js` next to the app's config:

```js
const { withWiretrace } = require("/path/to/Wiretrace/packages/client/src/metro/index.cjs")

module.exports = withWiretrace(require("./metro.config.js"))
```

```bash
echo metro.wiretrace.config.js >> .git/info/exclude
```

```bash
npx react-native start --config metro.wiretrace.config.js
```

**Expo** (`expo start`) always reads `metro.config.js` and has no flag for another file.

- The app has no `metro.config.js`: create the one from the team setup above with the checkout
  path, and add `metro.config.js` to `.git/info/exclude`.
- The app has one: wrap its export locally, then tell git to ignore your edit:

```bash
git update-index --skip-worktree metro.config.js
```

Undo it with `git update-index --no-skip-worktree metro.config.js` before pulling a change to
that file or editing it for real; git refuses to overwrite a skip-worktree file that changed
upstream.

`.git/info/exclude` works like `.gitignore` but stays on your machine, so nothing about
Wiretrace reaches the repository.

## Options

`withWiretrace(config, { app: "my-app", hubPort: 8099 })`. The app name shown in Wiretrace
defaults to the project folder's name.

## What it captures

| Traffic                            | How it is captured                                     |
| ---------------------------------- | ------------------------------------------------------ |
| `fetch`                            | the SDK wraps `globalThis.fetch`                       |
| `XMLHttpRequest`, which axios uses | the SDK patches `XMLHttpRequest`'s prototype           |
| `WebSocket`                        | the SDK replaces the global `WebSocket` with a wrapper |
| `console.*`                        | the SDK wraps `console`                                |
| Uncaught errors                    | the SDK chains React Native's global error handler     |

- A `fetch` built on `XMLHttpRequest`, as in bare React Native, is reported once, by the fetch
  wrapper.
- The dev server's own traffic is skipped: Metro's hot reload and log sockets, which echo every
  console line, and LogBox's symbolication requests.

## How it works

- Metro resolves each bundle's entry through the config's resolver. For the main bundle of a
  development build on iOS or Android, `withWiretrace` answers with the SDK's
  `src/react-native/entry.ts`, which starts the SDK and then imports the app's real entry. The
  app's entry file is not changed, so its line numbers stay the same. Lazy bundles, such as
  Expo Router's async routes, are left as they are.
- The start options (app name, hub URL) go to `node_modules/.cache/wiretrace/config.js` in the
  app, written when Metro loads its config.
- A checkout outside the app is added to Metro's `watchFolders`, and the SDK's `react-native`
  import resolves to the app's copy.

## How the app finds the hub

The device reuses the host it loaded the bundle from, with port 8099: a bundle from
`http://192.168.1.5:8081` reports to `ws://192.168.1.5:8099/ingest`. Set `WIRETRACE_HUB_URL`
before starting Metro when that does not fit:

- **iOS simulator under Expo Go.** Expo Go loads from the Mac's LAN address, so the hub must
  accept connections on it. If the macOS firewall blocks Wiretrace, either allow it or use
  `WIRETRACE_HUB_URL=ws://localhost:8099/ingest`; the simulator shares the Mac's network.
- **Android device over USB** loading from `localhost`: also run `adb reverse tcp:8099 tcp:8099`.
- **A hub on another machine:** its address.

When no hub answers within 5 s of app start, the SDK restores `fetch`, `console` and the error
handler, stops connecting and logs one line saying so; the app runs as if the SDK were not
there. Open Wiretrace and reload the app to capture again.

## Things to know

- **Redaction** happens on the device before anything is sent; the rules are in
  [schema.md](schema.md#redaction).
- **Bodies** are capped at 64 KB (HTTP) and 16 KB (WS frames) and marked truncated.
- **Device info** is not filled in; sessions show the app and platform only.
