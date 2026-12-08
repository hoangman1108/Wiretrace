import { afterEach, describe, expect, test } from "bun:test"

import { activeClient, setActiveClient } from "../src/client"
import { instrumentConsole } from "../src/console"
import { recordError } from "../src/errors"
import { instrumentFetch } from "../src/fetch"
import type { ConsoleLike } from "../src/runtime"
import type { HttpExchange, WsClose, WsFrame } from "../src/schema.gen"
import { wrapWebSocket } from "../src/websocket"
import { FakeHub, settle, startClient } from "./helpers"

afterEach(() => {
  activeClient()?.stop()
  setActiveClient(undefined)
})

/** Mimics nitro-networking's FetchResponse: Headers-like headers and clone(). */
const nitroResponse = (status: number, text: string, headers: Record<string, string>) => {
  const make = () => ({
    status,
    statusText: status === 401 ? "Unauthorized" : "OK",
    headers: {
      forEach: (callback: (value: string, name: string) => void) => {
        for (const [name, value] of Object.entries(headers)) callback(value, name)
      },
    },
    text: async () => text,
    clone: () => make(),
  })
  return make()
}

describe("fetch", () => {
  test("records request and response with redaction, returns the app's response untouched", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const response = nitroResponse(401, '{"error":"expired","refresh_token":"r"}', {
      "Content-Type": "application/json",
      "Set-Cookie": "sid=1",
    })
    const fetch = instrumentFetch(async () => response, activeClient)
    const returned = await fetch("https://api.x.io/v1/me?token=abc", {
      method: "post",
      headers: { "Authorization": "Bearer t", "Content-Type": "application/json" },
      body: JSON.stringify({ password: "p", user: "a" }),
    })
    expect(returned).toBe(response)
    await settle()
    const event = hub.events[0] as unknown as HttpExchange & { type: string }
    expect(event).toMatchObject({
      type: "http",
      method: "POST",
      url: "https://api.x.io/v1/me?token=[redacted]",
      request: {
        headers: { "authorization": "[redacted]", "content-type": "application/json" },
        body: { kind: "json", json: { password: "[redacted]", user: "a" } },
      },
      response: {
        status: 401,
        statusText: "Unauthorized",
        headers: { "content-type": "application/json", "set-cookie": "[redacted]" },
        body: { kind: "json", json: { error: "expired", refresh_token: "[redacted]" } },
      },
    })
    expect(event.durationMs).toBeGreaterThanOrEqual(0)
  })

  test("a failed request is recorded with its error and still throws", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const fetch = instrumentFetch(async () => {
      throw new TypeError("Network request failed")
    }, activeClient)
    await expect(fetch("https://api.x.io/v1/orders", { method: "POST", body: new ArrayBuffer(8) })).rejects.toThrow(
      "Network request failed"
    )
    await settle()
    expect(hub.events[0]).toMatchObject({
      type: "http",
      method: "POST",
      request: { body: { kind: "binary", size: 8 } },
      error: { name: "TypeError", message: "Network request failed" },
    })
  })

  test("binary responses are not read", async () => {
    const hub = new FakeHub()
    startClient(hub)
    let read = false
    const response = { ...nitroResponse(200, "", { "content-type": "image/png", "content-length": "42" }) }
    response.clone = () => {
      read = true
      return nitroResponse(200, "", {})
    }
    await instrumentFetch(async () => response, activeClient)("https://cdn.x.io/a.png")
    await settle()
    expect(read).toBe(false)
    expect(hub.events[0]).toMatchObject({ response: { body: { kind: "binary", size: 42, contentType: "image/png" } } })
  })

  test("without a running client fetch passes straight through", async () => {
    const fetch = instrumentFetch(async () => "raw", activeClient)
    expect(await fetch("https://x.io")).toBe("raw")
  })
})

type Listener = (...args: unknown[]) => void

/** Mimics nitro-networking's WebSocket: listener methods, promise send, no close code. */
class FakeNitroSocket {
  static instances: FakeNitroSocket[] = []
  readonly sent: unknown[] = []
  private readonly listeners: Record<string, Listener[]> = {}
  constructor(readonly url: string) {
    FakeNitroSocket.instances.push(this)
  }
  private add(kind: string, listener: Listener) {
    ;(this.listeners[kind] ??= []).push(listener)
    return { remove: () => undefined }
  }
  addOnOpenedListener(listener: Listener) {
    return this.add("open", listener)
  }
  addOnMessageReceivedListener(listener: Listener) {
    return this.add("message", listener)
  }
  addOnClosedListener(listener: Listener) {
    return this.add("close", listener)
  }
  addOnErrorListener(listener: Listener) {
    return this.add("error", listener)
  }
  async send(data: string | ArrayBuffer) {
    this.sent.push(data)
  }
  close() {
    this.fire("close")
  }
  fire(kind: string, ...args: unknown[]) {
    for (const listener of this.listeners[kind] ?? []) listener(...args)
  }
}

/** Mimics the standard WebSocket: EventTarget with code/reason on close. */
class FakeStandardSocket extends EventTarget {
  static readonly OPEN = 1
  readonly sent: unknown[] = []
  onmessage: unknown = null
  constructor(
    readonly url: string,
    readonly protocols?: string | string[]
  ) {
    super()
  }
  send(data: string) {
    this.sent.push(data)
  }
  close(code = 1000, reason = "") {
    this.dispatchEvent(Object.assign(new Event("close"), { code, reason, wasClean: true }))
  }
}

const handler = () => undefined

describe("WebSocket", () => {
  test("Nitro sockets report connect, open, frames both ways and who closed", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const NitroSocket = wrapWebSocket(FakeNitroSocket)
    const socket = new NitroSocket("wss://ws.x.io/?token=abc")
    const raw = FakeNitroSocket.instances.at(-1)
    if (!raw) throw new Error("socket not constructed")
    const received: unknown[] = []
    socket.addOnMessageReceivedListener((data: unknown) => received.push(data))
    raw.fire("open")
    await socket.send(JSON.stringify({ op: "auth", data: { access_token: "bearer x" } }))
    raw.fire("message", '{"channel":"ticker","price":"1"}')
    socket.close()
    await settle()

    expect(socket).toBeInstanceOf(FakeNitroSocket)
    expect(raw.sent).toEqual(['{"op":"auth","data":{"access_token":"bearer x"}}'])
    expect(received).toEqual(['{"channel":"ticker","price":"1"}'])
    const types = hub.events.map((event) => event.type)
    expect(types).toEqual(["ws.connect", "ws.open", "ws.frame", "ws.frame", "ws.close"])
    const [connect, , out, incoming, close] = hub.events as unknown as (WsFrame & WsClose)[]
    expect(connect?.url).toBe("wss://ws.x.io/?token=[redacted]")
    expect(connect?.socketId).toBe("20261208-120000-test.ws1")
    expect(out).toMatchObject({
      dir: "out",
      data: { kind: "json", json: { op: "auth", data: { access_token: "[redacted]" } } },
    })
    expect(incoming).toMatchObject({ dir: "in", data: { kind: "json", json: { channel: "ticker" } } })
    expect(close).toMatchObject({ initiator: "client" })
  })

  test("standard sockets report close code and reason, remote close, and keep statics", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const Standard = wrapWebSocket(FakeStandardSocket)
    expect(Standard.OPEN).toBe(1)
    const socket = new Standard("wss://ws.x.io", ["v1"])
    // oxlint-disable-next-line unicorn/prefer-add-event-listener -- checks on* handler identity through the proxy
    socket.onmessage = handler
    socket.dispatchEvent(new Event("open"))
    socket.dispatchEvent(Object.assign(new Event("message"), { data: "pong" }))
    socket.dispatchEvent(Object.assign(new Event("close"), { code: 4001, reason: "jwt expired", wasClean: true }))
    await settle()
    expect(socket.onmessage).toBe(handler)
    expect(hub.events[0]).toMatchObject({ type: "ws.connect", protocols: ["v1"] })
    expect(hub.events.at(-1)).toMatchObject({
      type: "ws.close",
      initiator: "remote",
      code: 4001,
      reason: "jwt expired",
      wasClean: true,
    })
    expect(hub.events[2]).toMatchObject({ type: "ws.frame", dir: "in", data: { kind: "text", text: "pong" } })
  })
})

describe("console and errors", () => {
  test("console calls are recorded with level, redacted message and args, then forwarded", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const calls: unknown[][] = []
    const target: ConsoleLike = {
      debug: (...args) => calls.push(args),
      log: (...args) => calls.push(args),
      info: (...args) => calls.push(args),
      warn: (...args) => calls.push(args),
      error: (...args) => calls.push(args),
    }
    const undo = instrumentConsole(target, activeClient)
    const cyclic: Record<string, unknown> = { password: "p", id: 7 }
    cyclic.self = cyclic
    target.warn("refresh failed", cyclic)
    target.log("token=abc sent")
    undo()
    target.log("after undo")
    await settle()

    expect(calls.length).toBe(3)
    expect(hub.events.length).toBe(2)
    expect(hub.events[0]).toMatchObject({
      type: "log",
      level: "warn",
      args: ["refresh failed", { password: "[redacted]", id: 7, self: "[Circular]" }],
    })
    expect(hub.events[1]).toMatchObject({ type: "log", level: "log", message: "token=[redacted] sent" })
    expect(hub.events[1]).not.toHaveProperty("args")
  })

  test("reported errors keep name, message and stack", async () => {
    const hub = new FakeHub()
    const client = startClient(hub)
    recordError(client, new RangeError("bad index"), "manual", true)
    recordError(client, "plain string", "promise", false)
    await settle()
    expect(hub.events[0]).toMatchObject({
      type: "error",
      name: "RangeError",
      message: "bad index",
      source: "manual",
      fatal: true,
    })
    expect(hub.events[0]).toHaveProperty("stack")
    expect(hub.events[1]).toMatchObject({ name: "Error", message: "plain string", source: "promise" })
  })
})
