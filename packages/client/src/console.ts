import { truncateUtf8 } from "./body"
import type { DevtoolsClient } from "./client"
import { type ConsoleLike, type ConsoleMethod, isRecord } from "./runtime"
import type { LogLevel } from "./schema.gen"

const METHODS: readonly ConsoleMethod[] = ["debug", "log", "info", "warn", "error"]
const MAX_MESSAGE_BYTES = 4096
const MAX_ARGS = 10
const MAX_DEPTH = 6

/** Turns any value into plain JSON: handles cycles, errors, functions, bigints and maps. */
export const toJson = (value: unknown, depth = 0, seen = new WeakSet<object>()): unknown => {
  if (value === null || typeof value === "string" || typeof value === "boolean") return value
  if (typeof value === "number") return Number.isFinite(value) ? value : String(value)
  if (typeof value === "bigint") return `${value}n`
  if (typeof value === "undefined") return "undefined"
  if (typeof value === "function") return `[Function ${value.name || "anonymous"}]`
  if (typeof value === "symbol") return value.toString()
  if (value instanceof Error) return { name: value.name, message: value.message, stack: value.stack }
  if (value instanceof Date) return value.toISOString()
  if (seen.has(value)) return "[Circular]"
  if (depth >= MAX_DEPTH) return "[Object]"
  seen.add(value)
  if (Array.isArray(value)) return value.slice(0, 100).map((item) => toJson(item, depth + 1, seen))
  if (value instanceof Map) return toJson(Object.fromEntries(value), depth, seen)
  if (value instanceof Set) return toJson([...value], depth, seen)
  const out: Record<string, unknown> = {}
  for (const [key, item] of Object.entries(value)) out[key] = toJson(item, depth + 1, seen)
  return out
}

const format = (arg: unknown): string => {
  if (typeof arg === "string") return arg
  if (arg instanceof Error) return `${arg.name}: ${arg.message}`
  try {
    return JSON.stringify(toJson(arg)) ?? String(arg)
  } catch {
    return String(arg)
  }
}

/** Reports every console call as a `log` event, then calls the original. Returns the undo. */
export const instrumentConsole = (target: ConsoleLike, client: () => DevtoolsClient | undefined): (() => void) => {
  const undo: (() => void)[] = []
  let reporting = false
  for (const method of METHODS) {
    const original = target[method]
    if (typeof original !== "function") continue
    const patched = (...args: unknown[]) => {
      const active = client()
      if (active && !reporting) {
        reporting = true
        try {
          const level: LogLevel = method
          const message = active.redactor.text(truncateUtf8(args.map(format).join(" "), MAX_MESSAGE_BYTES))
          const raw = args.some((arg) => typeof arg !== "string")
          const json = raw ? args.slice(0, MAX_ARGS).map((arg) => active.redactor.json(toJson(arg))) : undefined
          active.emit({ type: "log", level, message, ...(json ? { args: json } : {}) })
        } finally {
          reporting = false
        }
      }
      original.apply(target, args)
    }
    target[method] = patched
    // A wrapper the app added on top still calls `patched`, so restoring here would drop that wrapper.
    undo.push(() => {
      if (target[method] === patched) target[method] = original
    })
  }
  return () => {
    for (const restore of undo) restore()
  }
}

export const isConsoleLike = (value: unknown): value is ConsoleLike =>
  isRecord(value) && typeof value.log === "function"
