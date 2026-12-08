/**
 * SDK -> real hub binary -> JSONL -> real CLI. Needs `cargo build` first (`bun run test` does it).
 */
import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { startWiretrace, wrapWebSocket } from "../src/index"

const binary = join(import.meta.dir, "../../../target/debug/wiretrace")
const dataDir = mkdtempSync(join(tmpdir(), "wiretrace-e2e-"))
let hub: ReturnType<typeof Bun.spawn> | undefined
let hubPort = 0

const freePort = () => {
  const probe = Bun.serve({ port: 0, fetch: () => new Response() })
  const port = probe.port
  probe.stop(true)
  if (port === undefined) throw new Error("no free port")
  return port
}

beforeAll(async () => {
  if (!existsSync(binary)) throw new Error(`${binary} missing: run cargo build first`)
  hubPort = freePort()
  hub = Bun.spawn([binary, "--dir", dataDir, "hub", "--host", "127.0.0.1", "--port", String(hubPort), "--no-bonjour"], {
    stdout: "ignore",
    stderr: "ignore",
  })
  // Polling a starting process: each attempt must finish before the next.
  for (let attempt = 0; attempt < 50; attempt++) {
    // oxlint-disable-next-line no-await-in-loop
    const up = await fetch(`http://127.0.0.1:${hubPort}/api/sessions`, { headers: { host: "localhost" } }).catch(
      () => undefined
    )
    if (up?.ok) return
    // oxlint-disable-next-line no-await-in-loop
    await Bun.sleep(100)
  }
  throw new Error("hub did not start")
})

afterAll(() => {
  hub?.kill()
  rmSync(dataDir, { recursive: true, force: true })
})

const cli = (...args: string[]) => {
  const result = Bun.spawnSync([binary, "--dir", dataDir, ...args])
  if (result.exitCode !== 0) throw new Error(result.stderr.toString())
  return result.stdout.toString()
}

test("fetch, WebSocket and console events reach the hub and the CLI", async () => {
  const api = Bun.serve({
    port: 0,
    fetch: (request, server) => {
      if (server.upgrade(request)) return undefined
      return Response.json(
        { error: "expired", access_token: "leak" },
        { status: 401, headers: { "set-cookie": "sid=1" } }
      )
    },
    websocket: {
      message: (socket, message) => {
        socket.send(`echo:${String(message)}`)
      },
    },
  })

  const devtools = startWiretrace({
    hubUrl: `ws://127.0.0.1:${hubPort}/ingest`,
    app: "e2e",
    platform: "web",
    build: { version: "0.0.1" },
    WebSocket,
    errors: false,
  })
  try {
    const response = await fetch(`http://127.0.0.1:${api.port}/v1/me`, { headers: { authorization: "Bearer secret" } })
    expect(response.status).toBe(401)
    expect(await response.json()).toEqual({ error: "expired", access_token: "leak" })

    const AppSocket = wrapWebSocket(WebSocket)
    const socket = new AppSocket(`ws://127.0.0.1:${api.port}/stream`)
    await new Promise((resolve) => socket.addEventListener("open", resolve))
    const echoed = new Promise((resolve) => socket.addEventListener("message", resolve))
    socket.send(JSON.stringify({ op: "auth", data: { access_token: "bearer x" } }))
    await echoed
    socket.close()
    console.warn("e2e warning", { password: "p" })
    devtools.reportError(new Error("boom"))
    await Bun.sleep(400)
  } finally {
    devtools.stop()
    api.stop(true)
  }

  const sessions = cli("sessions", "--json")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
  expect(sessions[0]).toMatchObject({ id: devtools.sessionId, app: "e2e", platform: "web", version: "0.0.1" })

  const failing = cli("tail", "--json", "--status", ">=400")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
  expect(failing).toHaveLength(1)
  expect(failing[0]).toMatchObject({
    type: "http",
    method: "GET",
    request: { headers: { authorization: "[redacted]" } },
    response: {
      status: 401,
      headers: { "set-cookie": "[redacted]" },
      body: { kind: "json", json: { error: "expired", access_token: "[redacted]" } },
    },
  })

  const types = cli("tail", "--json", "-n", "100")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line).type)
  expect(types).toEqual(
    expect.arrayContaining(["session", "http", "ws.connect", "ws.open", "ws.frame", "ws.close", "log", "error"])
  )

  const frames = cli("tail", "--json", "--type", "ws.frame")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
  expect(frames.map((frame) => frame.dir)).toEqual(["out", "in"])
  expect(frames[0].data.json.data.access_token).toBe("[redacted]")

  const shown = JSON.parse(cli("show", failing[0].id))
  expect(shown.id).toBe(failing[0].id)

  const raw = await Bun.file(join(dataDir, "sessions", `${devtools.sessionId}.jsonl`)).text()
  expect(raw).not.toContain("secret")
  expect(raw).not.toContain("leak")
  expect(raw).not.toContain("bearer x")
})
