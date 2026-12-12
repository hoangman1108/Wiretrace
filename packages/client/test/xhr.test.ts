import { afterEach, describe, expect, test } from "bun:test"

import { activeClient, setActiveClient } from "../src/client"
import { instrumentFetch } from "../src/fetch"
import type { HttpExchange } from "../src/schema.gen"
import { instrumentXhr } from "../src/xhr"
import { FakeHub, settle, startClient } from "./helpers"

/** Mimics React Native's XMLHttpRequest: methods on the prototype, one event per outcome. */
class FakeXhr {
  status = 0
  statusText = ""
  responseType = ""
  response: unknown = ""
  responseText = ""
  sent: unknown[] = []
  private headers = ""
  private listeners = new Map<string, (() => void)[]>()

  open(_method: string, _url: string) {}
  setRequestHeader(_name: string, _value: string) {}
  send(body?: unknown) {
    this.sent.push(body)
  }
  getAllResponseHeaders() {
    return this.headers
  }
  addEventListener(type: string, listener: () => void) {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener])
  }
  respond(status: number, text: string, headers: string) {
    Object.assign(this, { status, statusText: status === 201 ? "Created" : "", headers })
    if (this.responseType === "json") this.response = JSON.parse(text)
    else this.responseText = text
    this.fire("load")
  }
  fire(type: string) {
    for (const listener of this.listeners.get(type) ?? []) listener()
  }
}

const originalMethods = { ...Object.getOwnPropertyDescriptors(FakeXhr.prototype) }
const originalSend = FakeXhr.prototype.send
const neverIgnore = () => false

const httpEvents = (hub: FakeHub) => hub.events.filter((event) => event.type === "http") as unknown as HttpExchange[]

afterEach(() => {
  activeClient()?.stop()
  setActiveClient(undefined)
  Object.defineProperties(FakeXhr.prototype, originalMethods)
})

describe("XMLHttpRequest", () => {
  test("records an axios-style request and response with redaction", async () => {
    const hub = new FakeHub()
    startClient(hub)
    instrumentXhr(FakeXhr, activeClient, neverIgnore)
    const xhr = new FakeXhr()
    xhr.open("post", "https://api.x.io/v1/login?api_key=k")
    xhr.setRequestHeader("Authorization", "Bearer t")
    xhr.setRequestHeader("Content-Type", "application/json")
    xhr.send(JSON.stringify({ password: "p", user: "a" }))
    xhr.respond(201, '{"session_token":"s","ok":true}', "Content-Type: application/json\r\nX-Id: 7\r\n")
    await settle()
    expect(xhr.sent).toEqual(['{"password":"p","user":"a"}'])
    expect(httpEvents(hub)[0]).toMatchObject({
      method: "POST",
      url: "https://api.x.io/v1/login?api_key=[redacted]",
      request: {
        headers: { "authorization": "[redacted]", "content-type": "application/json" },
        body: { kind: "json", json: { password: "[redacted]", user: "a" } },
      },
      response: {
        status: 201,
        statusText: "Created",
        headers: { "content-type": "application/json", "x-id": "7" },
        body: { kind: "json", json: { session_token: "[redacted]", ok: true } },
      },
    })
  })

  test("reads a json responseType and records how a failed request ended", async () => {
    const hub = new FakeHub()
    startClient(hub)
    instrumentXhr(FakeXhr, activeClient, neverIgnore)
    const json = new FakeXhr()
    json.responseType = "json"
    json.open("GET", "https://api.x.io/v1/prices")
    json.send()
    json.respond(200, '{"btc":1}', "content-type: application/json")
    const timedOut = new FakeXhr()
    timedOut.open("GET", "https://api.x.io/v1/slow")
    timedOut.send()
    timedOut.fire("timeout")
    await settle()
    const [prices, slow] = httpEvents(hub)
    expect(prices).toMatchObject({ response: { body: { kind: "json", json: { btc: 1 } } } })
    expect(slow).toMatchObject({ url: "https://api.x.io/v1/slow", error: { name: "TimeoutError" } })
    expect(slow).not.toHaveProperty("response")
  })

  test("a fetch polyfill built on XMLHttpRequest is reported once, by the fetch wrapper", async () => {
    const hub = new FakeHub()
    startClient(hub)
    instrumentXhr(FakeXhr, activeClient, neverIgnore)
    const polyfill = (input: unknown) => {
      const xhr = new FakeXhr()
      xhr.open("GET", String(input))
      xhr.send()
      return Promise.resolve({ status: 204, headers: {} })
    }
    await instrumentFetch(polyfill, activeClient)("https://api.x.io/v1/ping")
    await settle()
    expect(httpEvents(hub).map((event) => event.url)).toEqual(["https://api.x.io/v1/ping"])
  })

  test("ignored URLs, a stopped client and undo leave requests alone", async () => {
    const hub = new FakeHub()
    startClient(hub)
    const undo = instrumentXhr(FakeXhr, activeClient, (url) => url.includes(":8081/"))
    const devServer = new FakeXhr()
    devServer.open("POST", "http://192.168.1.5:8081/symbolicate")
    devServer.send("{}")
    devServer.respond(200, "{}", "")
    undo()
    expect(FakeXhr.prototype.send).toBe(originalSend)
    const afterUndo = new FakeXhr()
    afterUndo.open("GET", "https://api.x.io/v1/me")
    afterUndo.send()
    afterUndo.respond(200, "{}", "")
    await settle()
    expect(httpEvents(hub)).toEqual([])
  })
})
