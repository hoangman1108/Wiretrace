import { binaryBody, requestBody, textBody } from "./body"
import type { DevtoolsClient } from "./client"
import { type FetchLike, isRecord, monotonicNow } from "./runtime"
import type { Body, HttpExchange } from "./schema.gen"

interface HeadersLike {
  forEach(callback: (value: string, name: string) => void): void
}

const isHeadersLike = (value: unknown): value is HeadersLike =>
  isRecord(value) && typeof value.forEach === "function" && !Array.isArray(value)

/** Headers from a Headers-like object, an array of pairs, or a plain record. */
export const headerRecord = (headers: unknown): Record<string, string> => {
  const out: Record<string, string> = {}
  if (isHeadersLike(headers)) {
    headers.forEach((value, name) => {
      out[name.toLowerCase()] = value
    })
  } else if (Array.isArray(headers)) {
    for (const pair of headers) {
      if (Array.isArray(pair) && pair.length === 2) out[String(pair[0]).toLowerCase()] = String(pair[1])
    }
  } else if (isRecord(headers)) {
    for (const [name, value] of Object.entries(headers)) {
      if (value !== undefined && value !== null) out[name.toLowerCase()] = String(value)
    }
  }
  return out
}

const requestUrl = (input: unknown): string => {
  if (typeof input === "string") return input
  if (isRecord(input) && typeof input.url === "string") return input.url
  if (isRecord(input) && typeof input.href === "string") return input.href
  return String(input)
}

export const BINARY_TYPES = /^(image|audio|video|font)\/|octet-stream|application\/(pdf|zip|gzip|protobuf|x-protobuf)/

interface ResponseLike {
  status: number
  statusText?: string
  headers?: unknown
  clone?: () => { text(): Promise<string> }
}

const readResponseBody = async (
  client: DevtoolsClient,
  response: ResponseLike,
  headers: Record<string, string>
): Promise<Body | undefined> => {
  const contentType = headers["content-type"]
  if (contentType && BINARY_TYPES.test(contentType)) {
    return binaryBody(Number(headers["content-length"] ?? 0), contentType)
  }
  if (typeof response.clone !== "function") return undefined
  try {
    const text = await response.clone().text()
    if (text === "") return undefined
    return textBody(text, { maxBytes: client.maxBodyBytes, redactor: client.redactor, contentType })
  } catch {
    return undefined
  }
}

const errorInfo = (error: unknown) => ({
  name: error instanceof Error ? error.name : "Error",
  message: error instanceof Error ? error.message : String(error),
})

/** How many instrumented fetch calls are starting right now, on this thread. */
let starting = 0

/**
 * True while a fetch is being started. React Native's fetch polyfill sends an XMLHttpRequest
 * inside that call, which the XHR wrapper then leaves to this one.
 */
export const isInsideFetch = (): boolean => starting > 0

const startFetch = (original: FetchLike, input: unknown, init: unknown): Promise<unknown> => {
  starting++
  try {
    return original(input, init)
  } finally {
    starting--
  }
}

/**
 * Wraps a fetch so each request becomes one `http` event. The response body is read from a clone,
 * so the app's response is untouched and returned as soon as the original fetch resolves.
 * Requests to URLs `ignore` matches go straight to the original fetch.
 */
export const instrumentFetch =
  (original: FetchLike, client: () => DevtoolsClient | undefined, ignore = (_url: string) => false): FetchLike =>
  async (input, init) => {
    const active = client()
    if (!active || ignore(requestUrl(input))) return original(input, init)
    const ts = active.now()
    const started = monotonicNow()
    const options = isRecord(init) ? init : {}
    const source = isRecord(input) ? input : {}
    const method = String(options.method ?? source.method ?? "GET").toUpperCase()
    const rawHeaders = headerRecord(options.headers ?? source.headers)
    const body = requestBody(options.body, {
      maxBytes: active.maxBodyBytes,
      redactor: active.redactor,
      contentType: rawHeaders["content-type"],
    })
    const request: HttpExchange["request"] = {
      headers: active.redactor.headers(rawHeaders),
      ...(body ? { body } : {}),
    }
    const base = { method, url: active.redactor.url(requestUrl(input)), request }

    let response: unknown
    try {
      response = await startFetch(original, input, init)
    } catch (error) {
      active.emit({ type: "http", ...base, error: errorInfo(error), durationMs: monotonicNow() - started }, ts)
      throw error
    }
    if (isRecord(response) && typeof response.status === "number") {
      const result = response as unknown as ResponseLike
      const headers = headerRecord(result.headers)
      void readResponseBody(active, result, headers).then((responseBody) => {
        active.emit(
          {
            type: "http",
            ...base,
            response: {
              status: result.status,
              ...(result.statusText ? { statusText: result.statusText } : {}),
              headers: active.redactor.headers(headers),
              ...(responseBody ? { body: responseBody } : {}),
            },
            durationMs: monotonicNow() - started,
          },
          ts
        )
      })
    }
    return response
  }
