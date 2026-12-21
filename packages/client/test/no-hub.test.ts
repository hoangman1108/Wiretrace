/**
 * The plugin is in app.json but Wiretrace is not running: the SDK must undo every hook.
 */
import { afterEach, expect, test } from "bun:test"

import { activeClient } from "../src/client"
import { startWiretrace } from "../src/index"

const closedPort = () => {
  const probe = Bun.serve({ port: 0, fetch: () => new Response() })
  const port = probe.port
  probe.stop(true)
  if (port === undefined) throw new Error("no free port")
  return port
}

const originalInfo = console.info
const originalWarn = console.warn

afterEach(() => {
  console.info = originalInfo
  console.warn = originalWarn
})

const waitFor = async (done: () => boolean) => {
  // Polling a state change: each check must finish before the next.
  for (let attempt = 0; attempt < 50 && !done(); attempt++) {
    // oxlint-disable-next-line no-await-in-loop
    await Bun.sleep(20)
  }
}

test("with no hub listening, fetch, console and the active client are restored", async () => {
  const fetchBefore = globalThis.fetch
  const logBefore = console.log
  const notices: unknown[] = []
  console.info = (...args: unknown[]) => notices.push(args[0])
  const hubUrl = `ws://127.0.0.1:${closedPort()}/ingest`

  startWiretrace({ hubUrl, app: "test-app", platform: "ios", WebSocket })
  expect(globalThis.fetch).not.toBe(fetchBefore)
  await waitFor(() => activeClient() === undefined)

  expect(activeClient()).toBeUndefined()
  expect(globalThis.fetch).toBe(fetchBefore)
  expect(console.log).toBe(logBefore)
  expect(notices).toEqual([`wiretrace: no hub at ${hubUrl}, SDK off. Open Wiretrace and reload the app.`])
})

test("a console wrapper the app added after start survives the give-up", async () => {
  const printed: unknown[] = []
  console.info = () => undefined
  console.warn = (...args: unknown[]) => printed.push(args[0])
  startWiretrace({ hubUrl: `ws://127.0.0.1:${closedPort()}/ingest`, app: "test-app", platform: "ios", WebSocket })
  const warn = console.warn.bind(console)
  console.warn = (...args: unknown[]) => {
    if (args[0] !== "noise") warn(...args)
  }
  await waitFor(() => activeClient() === undefined)
  expect(activeClient()).toBeUndefined()

  console.warn("noise")
  console.warn("signal")
  expect(printed).toEqual(["signal"])
})

test("a server that accepts the socket but never welcomes is given up after giveUpMs", async () => {
  const silent = Bun.serve({
    port: 0,
    fetch: (request, server) => (server.upgrade(request) ? undefined : new Response()),
    websocket: { message: () => undefined },
  })
  console.info = () => undefined
  const fetchBefore = globalThis.fetch
  startWiretrace({
    hubUrl: `ws://127.0.0.1:${silent.port}/ingest`,
    app: "test-app",
    platform: "ios",
    WebSocket,
    giveUpMs: 100,
  })
  await waitFor(() => activeClient() === undefined)
  expect(activeClient()).toBeUndefined()
  expect(globalThis.fetch).toBe(fetchBefore)
  silent.stop(true)
})
