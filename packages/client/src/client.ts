import { Redactor } from "./redact"
import type { BuildInfo, DeviceInfo, Event, EventKind, Platform } from "./schema.gen"
import { SCHEMA_VERSION } from "./schema.gen"
import { HubTransport, type SocketFactory } from "./transport"

export const SDK_VERSION = "0.1.0"

export interface ClientOptions {
  hubUrl: string
  app: string
  platform: Platform
  device?: DeviceInfo
  build?: BuildInfo
  connect: SocketFactory
  redactKeys?: readonly string[]
  allowKeys?: readonly string[]
  maxBodyBytes?: number
  maxFrameBytes?: number
  bufferSize?: number
  /** Passed to the transport: the first connection's time limit and the no-hub callback. */
  giveUpMs?: number
  onGiveUp?: () => void
  /** For tests: fixes the clock and the session id. */
  now?: () => number
  sessionId?: string
}

const pad = (value: number, width = 2) => String(value).padStart(width, "0")

/** `YYYYMMDD-HHMMSS-xxxx` in device local time, so sessions sort by start. */
export const makeSessionId = (date: Date, random: () => number = Math.random): string => {
  const day = `${date.getFullYear()}${pad(date.getMonth() + 1)}${pad(date.getDate())}`
  const time = `${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}`
  let suffix = ""
  for (let i = 0; i < 4; i++) suffix += "abcdefghijklmnopqrstuvwxyz0123456789"[Math.floor(random() * 36)]
  return `${day}-${time}-${suffix}`
}

/** One session: assigns seq and ids, redacts, and hands events to the transport. */
export class DevtoolsClient {
  readonly sessionId: string
  readonly redactor: Redactor
  readonly maxBodyBytes: number
  readonly maxFrameBytes: number
  readonly now: () => number
  private seq = 0
  private socketCount = 0
  private readonly transport: HubTransport

  constructor(options: ClientOptions) {
    this.now = options.now ?? Date.now
    this.sessionId = options.sessionId ?? makeSessionId(new Date(this.now()))
    this.redactor = new Redactor({ redactKeys: options.redactKeys, allowKeys: options.allowKeys })
    this.maxBodyBytes = options.maxBodyBytes ?? 64 * 1024
    this.maxFrameBytes = options.maxFrameBytes ?? 16 * 1024
    const session = this.event(
      {
        type: "session",
        app: options.app,
        platform: options.platform,
        device: options.device ?? {},
        build: options.build ?? {},
        sdkVersion: SDK_VERSION,
      },
      this.now()
    )
    this.transport = new HubTransport({
      url: options.hubUrl,
      session,
      connect: options.connect,
      bufferSize: options.bufferSize ?? 2000,
      ...(options.giveUpMs ? { giveUpMs: options.giveUpMs } : {}),
      ...(options.onGiveUp ? { onGiveUp: options.onGiveUp } : {}),
    })
  }

  start(): void {
    this.transport.start()
  }

  stop(): void {
    this.transport.stop()
  }

  /** Records one event. `ts` defaults to now; pass the start time for spans like requests. */
  emit(kind: EventKind, ts: number = this.now()): Event {
    this.seq += 1
    const event = this.event(kind, ts)
    this.transport.push(event)
    return event
  }

  nextSocketId(): string {
    this.socketCount += 1
    return `${this.sessionId}.ws${this.socketCount}`
  }

  private event(kind: EventKind, ts: number): Event {
    return {
      v: SCHEMA_VERSION,
      id: `${this.sessionId}.${this.seq}`,
      sessionId: this.sessionId,
      seq: this.seq,
      ts,
      ...kind,
    }
  }
}

let active: DevtoolsClient | undefined

/** The running client; instrumentation is a no-op while there is none. */
export const activeClient = (): DevtoolsClient | undefined => active

export const setActiveClient = (client: DevtoolsClient | undefined): void => {
  active = client
}
