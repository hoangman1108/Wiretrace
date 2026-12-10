import { isRecord, runtime } from "./runtime"
import type { Event, HubMessage } from "./schema.gen"

/** The callbacks a hub connection reports to. Only text frames matter to the protocol. */
export interface SocketHandlers {
  onOpen(): void
  onMessage(text: string): void
  onClose(): void
}

export interface HubSocket {
  send(text: string): void
  close(): void
}

export type SocketFactory = (url: string, handlers: SocketHandlers) => HubSocket

/** Any constructor of a WebSocket: NitroUI's `nitro-networking` one or the standard one. */
export type WebSocketClass = new (url: string) => object

type Listen = (listener: (...args: never[]) => void) => unknown

/** NitroUI's `nitro-networking` WebSocket: listener methods and a promise-returning send. */
export interface NitroSocket {
  send(data: string | ArrayBuffer): Promise<void> | void
  close(): void
  addOnOpenedListener: Listen
  addOnMessageReceivedListener: Listen
  addOnClosedListener: Listen
  addOnErrorListener: Listen
}

/** The standard WebSocket of browsers and React Native. */
export interface StandardSocket {
  send(data: string): void
  close(code?: number, reason?: string): void
  addEventListener(type: string, listener: (event: unknown) => void): void
}

export const isNitroSocket = (socket: object): socket is NitroSocket =>
  typeof (socket as Partial<NitroSocket>).addOnMessageReceivedListener === "function"

export const isStandardSocket = (socket: object): socket is StandardSocket =>
  typeof (socket as Partial<StandardSocket>).addEventListener === "function"

const ignoreRejection = (result: unknown) => {
  if (result instanceof Promise) result.catch(() => undefined)
}

/** Connects with whichever WebSocket flavor the class turns out to construct. */
export const socketFactoryFor =
  (WebSocket: WebSocketClass): SocketFactory =>
  (url, handlers) => {
    const socket = new WebSocket(url)
    if (isNitroSocket(socket)) {
      socket.addOnOpenedListener(() => handlers.onOpen())
      socket.addOnMessageReceivedListener(((data: unknown) => {
        if (typeof data === "string") handlers.onMessage(data)
      }) as never)
      socket.addOnClosedListener(() => handlers.onClose())
      socket.addOnErrorListener(() => undefined)
      return { send: (text) => ignoreRejection(socket.send(text)), close: () => socket.close() }
    }
    if (isStandardSocket(socket)) {
      socket.addEventListener("open", () => handlers.onOpen())
      socket.addEventListener("message", (event) => {
        const data = isRecord(event) ? event.data : undefined
        if (typeof data === "string") handlers.onMessage(data)
      })
      socket.addEventListener("close", () => handlers.onClose())
      socket.addEventListener("error", () => undefined)
      return { send: (text) => socket.send(text), close: () => socket.close() }
    }
    throw new TypeError("wiretrace: unsupported WebSocket class, expected a Nitro or standard WebSocket")
  }

export interface TransportOptions {
  url: string
  /** The session line, sent as `hello` on every (re)connect. */
  session: Event
  connect: SocketFactory
  /** Newest events kept while disconnected. */
  bufferSize: number
  /** Delay to batch events into one frame. */
  flushMs?: number
  retryMinMs?: number
  retryMaxMs?: number
  /** How long the first connection may take before the SDK treats the hub as absent. */
  giveUpMs?: number
  /** Called once when the hub could not be reached at start; the transport is stopped by then. */
  onGiveUp?: () => void
}

const BATCH_SIZE = 200

type State = "connecting" | "handshaking" | "open" | "waiting" | "stopped"

/**
 * Streams events to the hub. Keeps the newest `bufferSize` events and resends everything the hub
 * does not have yet after each reconnect; the hub drops any seq it already stored. If the first
 * connection fails, the hub is not running: the transport stops for good instead of retrying.
 */
export class HubTransport {
  private buffer: Event[] = []
  private sentSeq = 0
  private state: State = "waiting"
  private socket: HubSocket | undefined
  private flushTimer: unknown
  private retryTimer: unknown
  private giveUpTimer: unknown
  private connectedOnce = false
  private retryMs: number

  constructor(private readonly options: TransportOptions) {
    this.retryMs = options.retryMinMs ?? 1000
  }

  start(): void {
    if (this.state !== "waiting") return
    this.giveUpTimer = runtime.setTimeout(() => this.giveUp(), this.options.giveUpMs ?? 5000)
    this.connect()
  }

  push(event: Event): void {
    if (this.state === "stopped") return
    this.buffer.push(event)
    if (this.buffer.length > this.options.bufferSize) {
      this.buffer.splice(0, this.buffer.length - this.options.bufferSize)
    }
    if (this.state === "open" && this.flushTimer === undefined) {
      this.flushTimer = runtime.setTimeout(() => this.flush(), this.options.flushMs ?? 50)
    }
  }

  stop(): void {
    this.state = "stopped"
    runtime.clearTimeout(this.flushTimer)
    runtime.clearTimeout(this.retryTimer)
    runtime.clearTimeout(this.giveUpTimer)
    this.socket?.close()
    this.socket = undefined
  }

  /** Events not yet sent to the hub. */
  pending(): number {
    return this.buffer.filter((event) => event.seq > this.sentSeq).length
  }

  private connect(): void {
    this.state = "connecting"
    try {
      this.socket = this.options.connect(this.options.url, {
        onOpen: () => this.handshake(),
        onMessage: (text) => this.receive(text),
        onClose: () => this.disconnected(),
      })
    } catch {
      this.disconnected()
    }
  }

  private handshake(): void {
    if (this.state !== "connecting") return
    this.state = "handshaking"
    this.send({ t: "hello", session: this.options.session })
  }

  private receive(text: string): void {
    let message: HubMessage
    try {
      message = JSON.parse(text) as HubMessage
    } catch {
      return
    }
    if (message.t !== "welcome" || this.state !== "handshaking") return
    this.sentSeq = message.lastSeq
    this.buffer = this.buffer.filter((event) => event.seq > message.lastSeq)
    this.state = "open"
    this.connectedOnce = true
    runtime.clearTimeout(this.giveUpTimer)
    this.retryMs = this.options.retryMinMs ?? 1000
    this.flush()
  }

  private flush(): void {
    runtime.clearTimeout(this.flushTimer)
    this.flushTimer = undefined
    if (this.state !== "open") return
    const unsent = this.buffer.filter((event) => event.seq > this.sentSeq)
    for (let start = 0; start < unsent.length; start += BATCH_SIZE) {
      const batch = unsent.slice(start, start + BATCH_SIZE)
      if (!this.send({ t: "events", events: batch })) return
      this.sentSeq = batch[batch.length - 1]?.seq ?? this.sentSeq
    }
  }

  private send(message: object): boolean {
    try {
      this.socket?.send(JSON.stringify(message))
      return true
    } catch {
      this.socket?.close()
      this.disconnected()
      return false
    }
  }

  private giveUp(): void {
    if (this.state === "stopped" || this.connectedOnce) return
    this.stop()
    this.options.onGiveUp?.()
  }

  private disconnected(): void {
    if (this.state === "stopped" || this.state === "waiting") return
    if (!this.connectedOnce) {
      this.giveUp()
      return
    }
    this.state = "waiting"
    this.socket = undefined
    runtime.clearTimeout(this.flushTimer)
    this.flushTimer = undefined
    this.retryTimer = runtime.setTimeout(() => this.connect(), this.retryMs)
    this.retryMs = Math.min(this.retryMs * 2, this.options.retryMaxMs ?? 10_000)
  }
}
