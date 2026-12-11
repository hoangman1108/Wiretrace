import { Platform, TurboModuleRegistry } from "react-native"
import config from "wiretrace:config"

import { requestUrl } from "../fetch"
import { hubUrlFor } from "../hub-url"
import { type Wiretrace, startWiretrace } from "../index"
import { type FetchLike, runtime } from "../runtime"
import type { WebSocketClass } from "../transport"
import { wrapWebSocket } from "../websocket"

/** The URL this bundle was loaded from, e.g. `http://192.168.1.5:8081/index.bundle?platform=ios`. */
const bundleUrl =
  TurboModuleRegistry.get<{ getConstants(): { scriptURL?: string } }>("SourceCode")?.getConstants().scriptURL ?? ""

/** `host:port` of a URL, or undefined when it has none. */
const authorityOf = (url: string): string | undefined => /^[a-z][a-z\d+.-]*:\/\/([^/?#]+)/i.exec(url)?.[1]

const devServer = authorityOf(bundleUrl)

/**
 * True for the dev server's own traffic: Metro's hot reload and log sockets, which echo every
 * console line, and LogBox's symbolication requests. Reporting them would bury the app's traffic.
 */
const isDevServer = (url: string): boolean => devServer !== undefined && authorityOf(url) === devServer

const reportingFetch =
  (appFetch: FetchLike, reporting: FetchLike): FetchLike =>
  (input, init) =>
    isDevServer(requestUrl(input)) ? appFetch(input, init) : reporting(input, init)

const reportingWebSocket = (AppWebSocket: WebSocketClass): WebSocketClass => {
  const Reporting = wrapWebSocket(AppWebSocket)
  return new Proxy(AppWebSocket, {
    construct: (Original, args: unknown[]) =>
      Reflect.construct(isDevServer(String(args[0])) ? Original : Reporting, args),
  })
}

const start = (): Wiretrace | undefined => {
  // The hub runs on the Mac that serves the bundle, so reuse the host the app already reached.
  const hubUrl = config.hubUrl ?? hubUrlFor(bundleUrl, config.hubPort)
  const AppWebSocket = runtime.WebSocket
  const appFetch = runtime.fetch
  if (!hubUrl || !AppWebSocket) return undefined
  const wiretrace = startWiretrace({
    hubUrl,
    app: config.app,
    platform: Platform.OS === "android" ? "android" : "ios",
    WebSocket: AppWebSocket,
  })
  if (appFetch && runtime.fetch) runtime.fetch = reportingFetch(appFetch, runtime.fetch)
  runtime.WebSocket = reportingWebSocket(AppWebSocket)
  return wiretrace
}

/** Started by the bundle entry `withWiretrace` adds, before any app code runs. */
export const wiretrace = start()
