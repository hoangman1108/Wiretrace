import { DevtoolsClient, setActiveClient } from "../src/client"
import type { Event } from "../src/schema.gen"
import type { HubSocket, SocketFactory, SocketHandlers } from "../src/transport"

/** An in-memory hub: answers hello with welcome and records every event sent. */
export class FakeHub {
  readonly events: Event[] = []
  readonly hellos: Event[] = []
  lastSeq = 0
  online = true
  private handlers: SocketHandlers | undefined

  readonly connect: SocketFactory = (_url, handlers): HubSocket => {
    this.handlers = handlers
    if (this.online) queueMicrotask(() => handlers.onOpen())
    else queueMicrotask(() => handlers.onClose())
    return {
      send: (text) => this.receive(text),
      close: () => undefined,
    }
  }

  /** Drops the current connection as a network failure would. */
  disconnect(): void {
    this.handlers?.onClose()
    this.handlers = undefined
  }

  private receive(text: string): void {
    const message = JSON.parse(text) as { t: string; session?: Event; events?: Event[] }
    if (message.t === "hello" && message.session) {
      this.hellos.push(message.session)
      const handlers = this.handlers
      queueMicrotask(() => handlers?.onMessage(JSON.stringify({ t: "welcome", lastSeq: this.lastSeq })))
      return
    }
    for (const event of message.events ?? []) {
      if (event.seq > this.lastSeq) {
        this.events.push(event)
        this.lastSeq = event.seq
      }
    }
  }
}

export const tick = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms))

/** Lets batched flushes (50 ms) and microtasks run. */
export const settle = () => tick(80)

export const startClient = (hub: FakeHub, overrides: Partial<ConstructorParameters<typeof DevtoolsClient>[0]> = {}) => {
  const client = new DevtoolsClient({
    hubUrl: "ws://hub.test/ingest",
    app: "test-app",
    platform: "ios",
    connect: hub.connect,
    sessionId: "20261208-120000-test",
    ...overrides,
  })
  setActiveClient(client)
  client.start()
  return client
}
