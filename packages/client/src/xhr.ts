import { binaryBody, requestBody, textBody } from "./body"
import type { DevtoolsClient } from "./client"
import { BINARY_TYPES, isInsideFetch } from "./fetch"
import { isRecord, monotonicNow } from "./runtime"
import type { Body, HttpExchange } from "./schema.gen"

/** The part of an XMLHttpRequest the SDK reads. */
export interface XhrLike {
  readonly status: number
  readonly statusText: string
  readonly responseType: string
  readonly response: unknown
  readonly responseText?: string
  getAllResponseHeaders(): string | null
  addEventListener(type: string, listener: () => void): void
}

export interface XhrPrototype {
  open(this: XhrLike, method: string, url: string | { toString(): string }, ...rest: unknown[]): void
  setRequestHeader(this: XhrLike, name: string, value: string): void
  send(this: XhrLike, body?: unknown): void
}

export interface XhrClass {
  prototype: XhrPrototype
}

interface Pending {
  method: string
  url: string
  headers: Record<string, string>
}

/** `getAllResponseHeaders()` text, one `name: value` per line, as a record with lowercase names. */
const parseHeaders = (raw: string | null): Record<string, string> => {
  const out: Record<string, string> = {}
  for (const line of (raw ?? "").split(/\r?\n/)) {
    const colon = line.indexOf(":")
    if (colon > 0) out[line.slice(0, colon).trim().toLowerCase()] = line.slice(colon + 1).trim()
  }
  return out
}

const responseBody = (client: DevtoolsClient, xhr: XhrLike, headers: Record<string, string>): Body | undefined => {
  const contentType = headers["content-type"]
  if (contentType && BINARY_TYPES.test(contentType)) {
    return binaryBody(Number(headers["content-length"] ?? 0), contentType)
  }
  const options = { maxBytes: client.maxBodyBytes, redactor: client.redactor, contentType }
  if (xhr.responseType === "" || xhr.responseType === "text") {
    const text = xhr.responseText ?? ""
    return text === "" ? undefined : textBody(text, options)
  }
  if (xhr.responseType === "json") {
    return xhr.response === null ? undefined : textBody(JSON.stringify(xhr.response), options)
  }
  return requestBody(xhr.response, options)
}

/** How a request without a response ended, named the way browsers name these failures. */
const FAILURES = {
  error: { name: "NetworkError", message: "network request failed" },
  timeout: { name: "TimeoutError", message: "request timed out" },
  abort: { name: "AbortError", message: "request aborted" },
} as const

/**
 * Reports each XMLHttpRequest as one `http` event, which is how axios sends requests in React
 * Native and browsers by default. It patches the class's prototype, so `instanceof` and every
 * existing reference keep working. Requests a fetch polyfill makes on top of XMLHttpRequest are
 * left to the fetch wrapper, so nothing is reported twice. Returns the undo.
 */
export const instrumentXhr = (
  Xhr: XhrClass,
  client: () => DevtoolsClient | undefined,
  ignore: (url: string) => boolean
): (() => void) => {
  const proto = Xhr.prototype
  const { open, setRequestHeader, send } = proto
  const pending = new WeakMap<XhrLike, Pending>()

  proto.open = function (method, url, ...rest) {
    pending.set(this, { method: String(method).toUpperCase(), url: String(url), headers: {} })
    open.call(this, method, url, ...rest)
  }
  proto.setRequestHeader = function (name, value) {
    const request = pending.get(this)
    if (request) request.headers[name.toLowerCase()] = String(value)
    setRequestHeader.call(this, name, value)
  }
  proto.send = function (body) {
    const request = pending.get(this)
    const active = client()
    pending.delete(this)
    if (request && active && !isInsideFetch() && !ignore(request.url)) report(active, this, request, body)
    send.call(this, body)
  }
  return () => {
    Object.assign(proto, { open, setRequestHeader, send })
  }
}

const report = (client: DevtoolsClient, xhr: XhrLike, request: Pending, body: unknown) => {
  const ts = client.now()
  const started = monotonicNow()
  const sent = requestBody(body, {
    maxBytes: client.maxBodyBytes,
    redactor: client.redactor,
    contentType: request.headers["content-type"],
  })
  const base: Pick<HttpExchange, "method" | "url" | "request"> = {
    method: request.method,
    url: client.redactor.url(request.url),
    request: { headers: client.redactor.headers(request.headers), ...(sent ? { body: sent } : {}) },
  }
  xhr.addEventListener("load", () => {
    const headers = parseHeaders(xhr.getAllResponseHeaders())
    const received = responseBody(client, xhr, headers)
    client.emit(
      {
        type: "http",
        ...base,
        response: {
          status: xhr.status,
          ...(xhr.statusText ? { statusText: xhr.statusText } : {}),
          headers: client.redactor.headers(headers),
          ...(received ? { body: received } : {}),
        },
        durationMs: monotonicNow() - started,
      },
      ts
    )
  })
  for (const failure of ["error", "timeout", "abort"] as const) {
    xhr.addEventListener(failure, () => {
      client.emit({ type: "http", ...base, error: FAILURES[failure], durationMs: monotonicNow() - started }, ts)
    })
  }
}

export const isXhrClass = (value: unknown): value is XhrClass =>
  typeof value === "function" && isRecord(value.prototype) && typeof value.prototype.send === "function"
