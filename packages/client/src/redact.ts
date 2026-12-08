import { isRecord } from "./runtime"
import { REDACTED } from "./schema.gen"

const SENSITIVE_HEADERS = new Set(["authorization", "cookie", "set-cookie", "proxy-authorization", "x-api-key"])
const SENSITIVE_HEADER_PARTS = ["token", "secret", "session"]

const SENSITIVE_KEY_PARTS = [
  "token",
  "secret",
  "password",
  "passcode",
  "authorization",
  "cookie",
  "signature",
  "privatekey",
  "mnemonic",
]
const SENSITIVE_KEYS = ["otp", "pin", "seed", "jwt", "apikey"]

const MAX_DEPTH = 32

/** `access_token`, `Access-Token` and `accessToken` all normalize to `accesstoken`. */
const normalizeKey = (key: string) => key.toLowerCase().replace(/[-_]/g, "")

/** Replaces sensitive values with `[redacted]` before anything leaves the device. */
export class Redactor {
  private readonly exactKeys: Set<string>

  constructor(extraKeys: readonly string[] = []) {
    this.exactKeys = new Set([...SENSITIVE_KEYS, ...extraKeys.map(normalizeKey)])
  }

  isSensitiveKey(key: string): boolean {
    const normalized = normalizeKey(key)
    if (this.exactKeys.has(normalized)) return true
    return SENSITIVE_KEY_PARTS.some((part) => normalized.includes(part))
  }

  isSensitiveHeader(name: string): boolean {
    const lower = name.toLowerCase()
    if (SENSITIVE_HEADERS.has(lower)) return true
    return SENSITIVE_HEADER_PARTS.some((part) => lower.includes(part)) || this.isSensitiveKey(lower)
  }

  /** Lower-cases names and redacts sensitive values. */
  headers(headers: Readonly<Record<string, string>>): Record<string, string> {
    const out: Record<string, string> = {}
    for (const [name, value] of Object.entries(headers)) {
      const lower = name.toLowerCase()
      out[lower] = this.isSensitiveHeader(lower) ? REDACTED : value
    }
    return out
  }

  /** Redacts sensitive query parameters, keeping the rest of the URL as written. */
  url(url: string): string {
    const queryStart = url.indexOf("?")
    if (queryStart === -1) return url
    const hashStart = url.indexOf("#", queryStart)
    const queryEnd = hashStart === -1 ? url.length : hashStart
    const query = this.formEncoded(url.slice(queryStart + 1, queryEnd))
    return `${url.slice(0, queryStart + 1)}${query}${url.slice(queryEnd)}`
  }

  /** Redacts `key=value` pairs of an `a=1&b=2` string. */
  formEncoded(text: string): string {
    return text
      .split("&")
      .map((pair) => {
        const equals = pair.indexOf("=")
        if (equals === -1) return pair
        return this.isSensitiveKey(safeDecode(pair.slice(0, equals))) ? `${pair.slice(0, equals + 1)}${REDACTED}` : pair
      })
      .join("&")
  }

  /** Returns a copy of a JSON value with sensitive keys redacted at any depth. */
  json(value: unknown, depth = 0): unknown {
    if (depth > MAX_DEPTH) return "[depth limit]"
    if (Array.isArray(value)) return value.map((item) => this.json(item, depth + 1))
    if (!isRecord(value)) return value
    const out: Record<string, unknown> = {}
    for (const [key, item] of Object.entries(value)) {
      out[key] = this.isSensitiveKey(key) ? REDACTED : this.json(item, depth + 1)
    }
    return out
  }

  /**
   * Best-effort redaction of free text that could not be parsed as JSON, such as a truncated body
   * or a log line: `"key": "value"`, `key=value` and `Bearer <token>`.
   */
  text(text: string): string {
    return text
      .replace(/("([^"\\]{1,64})"\s*:\s*)("(?:[^"\\]|\\.)*"|[^,{}[\]\s"]+)/g, (match, prefix: string, key: string) =>
        this.isSensitiveKey(key) ? `${prefix}"${REDACTED}"` : match
      )
      .replace(/\b([A-Za-z_][\w-]{0,63})=([^&\s"']+)/g, (match, key: string) =>
        this.isSensitiveKey(key) ? `${key}=${REDACTED}` : match
      )
      .replace(/\b(bearer|basic)\s+[\w\-.~+/]+=*/gi, `$1 ${REDACTED}`)
  }
}

const safeDecode = (text: string) => {
  try {
    return decodeURIComponent(text)
  } catch {
    return text
  }
}
