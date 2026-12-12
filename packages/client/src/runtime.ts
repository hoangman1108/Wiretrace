/**
 * The globals the SDK touches, typed by hand. The SDK runs on NitroUI (no DOM, no XMLHttpRequest,
 * Request or Response), React Native and browsers, so nothing here may assume a DOM.
 */

import type { WebSocketClass } from "./transport"

export type ConsoleMethod = "debug" | "log" | "info" | "warn" | "error"

export type ConsoleLike = Record<ConsoleMethod, (...args: unknown[]) => void>

export type FetchLike = (input: unknown, init?: unknown) => Promise<unknown>

export type GlobalErrorHandler = (error: unknown, isFatal?: boolean) => void

export interface RuntimeGlobals {
  fetch?: FetchLike
  WebSocket?: WebSocketClass
  /** React Native and browsers. */
  XMLHttpRequest?: unknown
  console?: ConsoleLike
  setTimeout(callback: () => void, ms?: number): unknown
  clearTimeout(timer: unknown): void
  performance?: { now(): number }
  /** Browsers. */
  addEventListener?(type: string, listener: (event: unknown) => void): void
  removeEventListener?(type: string, listener: (event: unknown) => void): void
  /** React Native and Hermes hosts. */
  ErrorUtils?: {
    getGlobalHandler(): GlobalErrorHandler
    setGlobalHandler(handler: GlobalErrorHandler): void
  }
}

export const runtime = globalThis as unknown as RuntimeGlobals

/** Milliseconds with sub-ms precision when the host has `performance.now`. */
export const monotonicNow = (): number => runtime.performance?.now() ?? Date.now()

export const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null
