import { afterEach, describe, expect, test } from "bun:test"

import { setActiveClient } from "../src/client"
import { FakeHub, settle, startClient } from "./helpers"

afterEach(() => setActiveClient(undefined))

describe("transport", () => {
  test("hello carries the session line, then events stream in seq order", async () => {
    const hub = new FakeHub()
    const client = startClient(hub, { app: "mobile-nitro", device: { model: "iPhone16,1" } })
    client.emit({ type: "log", level: "info", message: "one" })
    client.emit({ type: "log", level: "info", message: "two" })
    await settle()
    expect(hub.hellos[0]).toMatchObject({
      v: 1,
      id: "20261208-120000-test.0",
      seq: 0,
      type: "session",
      app: "mobile-nitro",
      device: { model: "iPhone16,1" },
      sdkVersion: "0.1.0",
    })
    expect(hub.events.map((event) => [event.id, event.seq])).toEqual([
      ["20261208-120000-test.1", 1],
      ["20261208-120000-test.2", 2],
    ])
    client.stop()
  })

  test("events made while the hub is down are sent after it comes back", async () => {
    const hub = new FakeHub()
    hub.online = false
    const client = startClient(hub, {})
    client.emit({ type: "log", level: "warn", message: "offline" })
    await settle()
    expect(hub.events).toEqual([])
    hub.online = true
    await Bun.sleep(1100)
    await settle()
    expect(hub.events.map((event) => event.seq)).toEqual([1])
    client.stop()
  })

  test("after a reconnect only events the hub lacks are resent", async () => {
    const hub = new FakeHub()
    const client = startClient(hub, {})
    client.emit({ type: "log", level: "log", message: "a" })
    await settle()
    hub.disconnect()
    client.emit({ type: "log", level: "log", message: "b" })
    await Bun.sleep(1100)
    await settle()
    expect(hub.hellos.length).toBe(2)
    expect(hub.events.map((event) => event.seq)).toEqual([1, 2])
    client.stop()
  })

  test("the buffer keeps only the newest events", async () => {
    const hub = new FakeHub()
    hub.online = false
    const client = startClient(hub, { bufferSize: 3 })
    for (let i = 0; i < 5; i++) client.emit({ type: "log", level: "log", message: String(i) })
    hub.online = true
    await Bun.sleep(1100)
    await settle()
    expect(hub.events.map((event) => event.seq)).toEqual([3, 4, 5])
    client.stop()
  })
})
