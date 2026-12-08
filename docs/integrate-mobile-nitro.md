# Wiring mb-devtools into `apps/mobile-nitro`

How to stream the NitroUI app's HTTP, WebSocket, console and error traffic to the hub. Every
path below is relative to `mono-js/apps/mobile-nitro` unless it says otherwise. None of this is
applied yet; it is the exact change to make in mono-js.

What you get after the steps:

| Traffic                                              | How it is captured                                          |
| ---------------------------------------------------- | ----------------------------------------------------------- |
| axios (`src/services/http/fetch-adapter.ts`)         | `globalThis.fetch` is wrapped by `startDevtools`            |
| `src/services/remote-config.ts`, Datadog HTTP client | same, they call the global `fetch`                          |
| `app-socket.ts`, `oracle-socket.ts`                  | import swap to the wrapped `WebSocket` (step 4)             |
| `console.*`                                          | wrapped by `startDevtools`                                  |
| errors                                               | `reportError` in `src/services/crash-reporting.ts` (step 5) |

## 1. Run the hub on the Mac

```bash
cd ~/Documents/moonbase/mb-devtools && bun run hub
```

The hub listens on `0.0.0.0:8099`, prints the LAN ingest URL, and serves the UI at
`http://localhost:8099`.

## 2. Add the SDK

The SDK ships as TypeScript source, so the app bundler compiles it like app code. This assumes
`mb-devtools` and `mono-js` are siblings in `~/Documents/moonbase`.

```bash
cd ~/Documents/moonbase/mono-js/apps/mobile-nitro && bun add -d @mb-devtools/client@file:../../../mb-devtools/packages/client
```

## 3. Start it first, in dev only

New file `src/services/devtools.ts`:

```ts
import { type Devtools, startDevtools, wrapWebSocket } from "@mb-devtools/client"
import { WebSocket as NitroWebSocket } from "nitro-networking"
import { DevBundles } from "nitro-ui-dev"

import { deviceInfo } from "~/utils/device-id"

const HUB_PORT = 8099

/** The hub runs on the same Mac as the dev server, so reuse the host the app already found. */
const hubUrl = (): string | undefined => {
  const override = process.env.EXPO_PUBLIC_DEVTOOLS_HUB_URL
  if (override) return override
  const host = new URL(DevBundles.getServerURL()).hostname
  return host ? `ws://${host}:${HUB_PORT}/ingest` : undefined
}

const start = (): Devtools | undefined => {
  const url = __DEV__ ? hubUrl() : undefined
  if (!url) return undefined
  return startDevtools({
    hubUrl: url,
    app: "mobile-nitro",
    platform: deviceInfo.osName.toLowerCase() === "android" ? "android" : "ios",
    device: { model: deviceInfo.model, osVersion: deviceInfo.osVersion, simulator: deviceInfo.isEmulator },
    WebSocket: NitroWebSocket,
  })
}

export const devtools = start()

/** Use in place of `nitro-networking`'s `WebSocket`; it is the original class when devtools is off. */
export const WebSocket: typeof NitroWebSocket = __DEV__ ? wrapWebSocket(NitroWebSocket) : NitroWebSocket
```

`startDevtools` takes the unwrapped `NitroWebSocket` for its own hub connection, so the hub
traffic is never reported to itself.

Import it first in `src/index.tsx`, before the storage migration, so the fetches and logs that
run at startup are captured:

```ts
// oxlint-disable-next-line import/no-unassigned-import -- must run before anything that fetches or logs
import "~/services/devtools"
// oxlint-disable-next-line import/no-unassigned-import -- must run before App's imports hydrate the stores
import "~/modules/rn-migration/run-rn-storage-migration"
```

How the app finds the hub: `DevBundles.getServerURL()` is the dev server URL the app found
over Bonjour (`_nitroui._tcp`), so its host is the Mac running both the dev server and the hub.
That works for the iOS simulator and for a device on the same Wi-Fi. `nitro-ui-dev` is not a
direct dependency of the app today (it resolves from the workspace root, installed with the
NitroUI CLI); add it to `devDependencies` from `vendor/` if the import does not resolve. Set
`EXPO_PUBLIC_DEVTOOLS_HUB_URL` when it does not fit, for example the Android emulator
(`ws://10.0.2.2:8099/ingest`) or a hub on another machine. `bundler/app-env.ts` already inlines
every `EXPO_PUBLIC_*` variable, so exporting it before `bun run start` is enough.

## 4. Wrap the app's sockets

In `src/services/socket/app-socket.ts` and `src/services/socket/oracle-socket.ts`, replace

```ts
import { WebSocket } from "nitro-networking"
```

with

```ts
import { WebSocket } from "~/services/devtools"
```

Nothing else changes: the wrapper constructs the real `nitro-networking` socket and returns it
behind a proxy that also reports `send`, `close` and every listener event. The UI's WS tab then
shows each socket with its frames in order. The `auth` frame that `app-socket.ts` sends has its
`access_token` value redacted before it leaves the device.

## 5. Report errors

NitroUI has no global error hook (`ErrorUtils` or `unhandledrejection`), so errors reach the hub
through the app's own reporter. In `src/services/crash-reporting.ts`, at the top of
`reportError`:

```ts
import { devtools } from "~/services/devtools"

export const reportError = (error: unknown, type: ErrorType = ErrorType.HANDLED, context?: ErrorContext) => {
  devtools?.reportError(error, type === ErrorType.FATAL)
  // existing body unchanged
}
```

## Things to know

- **Dev only.** `devtools` is `undefined` and `WebSocket` is the plain Nitro class when `__DEV__`
  is false. Whether the bundler then drops the SDK from release bundles is not verified yet;
  check the release bundle for the string `mb-devtools` once wired.
- **Redaction** happens on the device before anything is sent: `authorization`, `cookie`,
  `set-cookie`, keys ending in `token` or `session` (`access_token`, `two_fa_session`,
  `otpSession`) and secret, password, otp, pin, seed or mnemonic-like keys in headers, URLs,
  JSON bodies, form bodies and log messages. `token_symbol`, `tokens`, `base_token` and
  `quote_token` are kept. Add keys with `redactKeys`, keep more with `allowKeys`; the full rules
  are in [schema.md](schema.md#redaction).
- **Bodies** are capped at 64 KB (HTTP) and 16 KB (WS frames) and marked truncated. Binary
  content types are recorded by size only. A streamed response is read from `clone()` after the
  app gets it, so the app never waits on the SDK.
- **Nitro WebSocket listeners.** A Nitro socket buffers messages until its first listener and
  drops them while it has none. The wrapper adds its listeners right after construction, which
  matches what `app-socket.ts` already does, so no message is lost or delivered twice.
- **Offline.** While the hub is unreachable the SDK keeps the newest 2000 events and sends them
  after it reconnects; the hub drops any it already stored.

## Reading the traffic

- Humans: `http://localhost:8099`.
- CLI: `devtools tail --type http --status '>=400'`, `devtools show <event-id>`.
- Agents: add the MCP server (see the README) and use `query_events` / `get_event`.
