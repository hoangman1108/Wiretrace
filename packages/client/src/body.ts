import type { Redactor } from "./redact"
import { isRecord } from "./runtime"
import type { Body } from "./schema.gen"

/** UTF-8 byte length without TextEncoder, which some hosts lack. */
export const utf8Size = (text: string): number => {
  let size = 0
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0
    size += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4
  }
  return size
}

/** Cuts text to at most `maxBytes` UTF-8 bytes without splitting a character. */
export const truncateUtf8 = (text: string, maxBytes: number): string => {
  let size = 0
  let end = 0
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0
    size += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4
    if (size > maxBytes) break
    end += char.length
  }
  return text.slice(0, end)
}

export interface CaptureOptions {
  maxBytes: number
  redactor: Redactor
  contentType?: string | undefined
}

const looksLikeJson = (text: string, contentType: string | undefined) => {
  if (contentType?.includes("json")) return true
  const first = text.trimStart()[0]
  return first === "{" || first === "["
}

const withContentType = (contentType: string | undefined) => (contentType ? { contentType } : {})

/** A text payload: parsed JSON when complete and valid, otherwise redacted, truncated text. */
export const textBody = (text: string, options: CaptureOptions): Body => {
  const size = utf8Size(text)
  const base = { size, ...withContentType(options.contentType) }
  if (size <= options.maxBytes && looksLikeJson(text, options.contentType)) {
    try {
      return { ...base, kind: "json", json: options.redactor.json(JSON.parse(text)) }
    } catch {
      // Not JSON after all: kept as text below.
    }
  }
  if (options.contentType?.includes("x-www-form-urlencoded")) {
    text = options.redactor.formEncoded(text)
  }
  const truncated = size > options.maxBytes
  const kept = truncated ? truncateUtf8(text, options.maxBytes) : text
  return { ...base, kind: "text", text: options.redactor.text(kept), truncated }
}

export const binaryBody = (size: number, contentType?: string): Body => ({
  size,
  ...withContentType(contentType),
  kind: "binary",
})

const byteLength = (value: unknown): number | undefined => {
  if (value instanceof ArrayBuffer) return value.byteLength
  if (ArrayBuffer.isView(value)) return value.byteLength
  if (isRecord(value) && typeof value.size === "number") return value.size
  return undefined
}

/** A request body as passed to fetch: string, URLSearchParams, ArrayBuffer, Blob, FormData. */
export const requestBody = (body: unknown, options: CaptureOptions): Body | undefined => {
  if (body === undefined || body === null) return undefined
  if (typeof body === "string") return textBody(body, options)
  const size = byteLength(body)
  if (size !== undefined) return binaryBody(size, options.contentType)
  if (isRecord(body) && body.constructor?.name === "URLSearchParams") {
    const contentType = options.contentType ?? "application/x-www-form-urlencoded"
    return textBody(String(body), { ...options, contentType })
  }
  return binaryBody(0, options.contentType)
}
