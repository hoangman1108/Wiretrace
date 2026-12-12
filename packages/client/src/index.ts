import { DevtoolsClient, activeClient, setActiveClient } from "./client"
import { instrumentConsole } from "./console"
import { instrumentErrors, recordError } from "./errors"
import { instrumentFetch } from "./fetch"
import { runtime } from "./runtime"
import type { BuildInfo, DeviceInfo, Platform } from "./schema.gen"
import { type WebSocketClass, socketFactoryFor } from "./transport"
import { instrumentXhr, isXhrClass } from "./xhr"

export type * from "./schema.gen"
export { REDACTED, SCHEMA_VERSION } from "./schema.gen"
export { wrapWebSocket } from "./websocket"
export { SDK_VERSION, makeSessionId } from "./client"
export { Redactor, type RedactorOptions } from "./redact"

export interface WiretraceOptions {
  /** The hub's ingest URL, e.g. `ws://192.168.1.5:8099/ingest`. */
  hubUrl: string
  /** Short app id: `demo-app`, `mobile`, `www`. */
  app: string
  platform: Platform
  device?: DeviceInfo
  build?: BuildInfo
  /** The WebSocket class used to reach the hub. Pass the original class, not a wrapped one. */
  WebSocket: WebSocketClass
  /** Wrap `globalThis.fetch` (default true). */
  fetch?: boolean
  /** Report `XMLHttpRequest`, where the host has it (default true). axios uses it by default. */
  xhr?: boolean
  /** Requests to matching URLs are not reported, such as the dev server's own traffic. */
  ignoreUrl?: (url: string) => boolean
  /** Report console calls (default true). */
  console?: boolean
  /** Hook global error handlers where the host has them (default true). */
  errors?: boolean
  /** More JSON keys, query params and headers to redact. Wins over `allowKeys`. */
  redactKeys?: readonly string[]
  /** Keys to keep even though a built-in rule would redact them, such as `reward_token`. */
  allowKeys?: readonly string[]
  /** HTTP body capture limit in bytes (default 64 KB). */
  maxBodyBytes?: number
  /** WebSocket frame capture limit in bytes (default 16 KB). */
  maxFrameBytes?: number
  /** Events kept while the hub is unreachable (default 2000). */
  bufferSize?: number
  /**
   * How long to wait for the hub at start (default 5000 ms). With no hub by then, the SDK restores
   * every hook and stays off until the app reloads.
   */
  giveUpMs?: number
}

export interface Wiretrace {
  readonly sessionId: string
  /** Records a caught or fatal error, e.g. from the app's crash handler. */
  reportError(error: unknown, fatal?: boolean): void
  /** Restores fetch, XMLHttpRequest, console and error handlers and disconnects. */
  stop(): void
}

/**
 * Starts streaming this app's fetch, XMLHttpRequest, WebSocket, console and error activity to the
 * hub. Call it once, in development builds only, before the app creates sockets or sends requests.
 * When no hub answers at start, the SDK turns itself off and the app runs as if it were not
 * installed.
 */
export const startWiretrace = (options: WiretraceOptions): Wiretrace => {
  activeClient()?.stop()
  const undo: (() => void)[] = []
  const teardown = () => {
    for (let i = undo.length - 1; i >= 0; i--) undo[i]?.()
    undo.length = 0
    client.stop()
    if (activeClient() === client) setActiveClient(undefined)
  }
  const client = new DevtoolsClient({
    hubUrl: options.hubUrl,
    app: options.app,
    platform: options.platform,
    connect: socketFactoryFor(options.WebSocket),
    ...(options.device ? { device: options.device } : {}),
    ...(options.build ? { build: options.build } : {}),
    ...(options.redactKeys ? { redactKeys: options.redactKeys } : {}),
    ...(options.allowKeys ? { allowKeys: options.allowKeys } : {}),
    ...(options.maxBodyBytes ? { maxBodyBytes: options.maxBodyBytes } : {}),
    ...(options.maxFrameBytes ? { maxFrameBytes: options.maxFrameBytes } : {}),
    ...(options.bufferSize ? { bufferSize: options.bufferSize } : {}),
    ...(options.giveUpMs ? { giveUpMs: options.giveUpMs } : {}),
    onGiveUp: () => {
      teardown()
      runtime.console?.info(`wiretrace: no hub at ${options.hubUrl}, SDK off. Open Wiretrace and reload the app.`)
    },
  })
  setActiveClient(client)
  const current = () => (activeClient() === client ? client : undefined)

  const ignoreUrl = options.ignoreUrl ?? (() => false)
  const originalFetch = runtime.fetch
  if (options.fetch !== false && originalFetch) {
    runtime.fetch = instrumentFetch(originalFetch, current, ignoreUrl)
    undo.push(() => {
      runtime.fetch = originalFetch
    })
  }
  if (options.xhr !== false && isXhrClass(runtime.XMLHttpRequest)) {
    undo.push(instrumentXhr(runtime.XMLHttpRequest, current, ignoreUrl))
  }
  if (options.console !== false && runtime.console) undo.push(instrumentConsole(runtime.console, current))
  if (options.errors !== false) undo.push(instrumentErrors(runtime, current))
  client.start()

  return {
    sessionId: client.sessionId,
    reportError: (error, fatal = false) => recordError(client, error, "manual", fatal),
    stop: teardown,
  }
}
