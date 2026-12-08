import type { DevtoolsClient } from "./client"
import { type RuntimeGlobals, isRecord } from "./runtime"
import type { ErrorSource } from "./schema.gen"

/** Records an error as an `error` event. */
export const recordError = (client: DevtoolsClient, error: unknown, source: ErrorSource, fatal: boolean): void => {
  const isError = error instanceof Error
  const name = isError ? error.name : isRecord(error) && typeof error.name === "string" ? error.name : "Error"
  const message = isError
    ? error.message
    : isRecord(error) && typeof error.message === "string"
      ? error.message
      : String(error)
  const stack = isError ? error.stack : undefined
  client.emit({
    type: "error",
    name,
    message: client.redactor.text(message),
    ...(stack ? { stack } : {}),
    source,
    fatal,
  })
}

/**
 * Hooks the host's global error reporting: `ErrorUtils` on React Native and Hermes hosts, the
 * `error` and `unhandledrejection` events in browsers. Returns the undo. Hosts with neither (such
 * as NitroUI today) report through `devtools.reportError` from the app's own crash handler.
 */
export const instrumentErrors = (host: RuntimeGlobals, client: () => DevtoolsClient | undefined): (() => void) => {
  const undo: (() => void)[] = []
  const errorUtils = host.ErrorUtils
  if (errorUtils) {
    const previous = errorUtils.getGlobalHandler()
    errorUtils.setGlobalHandler((error, isFatal) => {
      const active = client()
      if (active) recordError(active, error, "global", isFatal ?? false)
      previous(error, isFatal)
    })
    undo.push(() => errorUtils.setGlobalHandler(previous))
  }
  const { addEventListener, removeEventListener } = host
  if (addEventListener && removeEventListener) {
    const onError = (event: unknown) => {
      const active = client()
      if (active && isRecord(event)) recordError(active, event.error ?? event.message, "global", false)
    }
    const onRejection = (event: unknown) => {
      const active = client()
      if (active && isRecord(event)) recordError(active, event.reason, "promise", false)
    }
    addEventListener.call(host, "error", onError)
    addEventListener.call(host, "unhandledrejection", onRejection)
    undo.push(() => {
      removeEventListener.call(host, "error", onError)
      removeEventListener.call(host, "unhandledrejection", onRejection)
    })
  }
  return () => {
    for (const step of undo) step()
  }
}
