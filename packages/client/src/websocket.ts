import { binaryBody, textBody } from "./body"
import type { DevtoolsClient } from "./client"
import { activeClient } from "./client"
import { isRecord } from "./runtime"
import type { Body } from "./schema.gen"
import { type WebSocketClass, isNitroSocket, isStandardSocket } from "./transport"

const frameBody = (client: DevtoolsClient, data: unknown): Body => {
  if (typeof data === "string") {
    return textBody(data, { maxBytes: client.maxFrameBytes, redactor: client.redactor })
  }
  if (data instanceof ArrayBuffer || ArrayBuffer.isView(data)) return binaryBody(data.byteLength)
  if (isRecord(data) && typeof data.size === "number") return binaryBody(data.size)
  return binaryBody(0)
}

const describe = (error: unknown) => {
  if (error instanceof Error) return error.message
  if (isRecord(error) && typeof error.message === "string") return error.message
  return "WebSocket error"
}

/** Reports the socket's lifecycle and incoming frames, for both WebSocket flavors. */
const observe = (
  socket: object,
  client: DevtoolsClient,
  ref: { socketId: string; url: string },
  closedByApp: () => boolean
) => {
  const closed = (extra: { code?: number; reason?: string; wasClean?: boolean }) =>
    client.emit({ type: "ws.close", ...ref, initiator: closedByApp() ? "client" : "remote", ...extra })
  if (isNitroSocket(socket)) {
    socket.addOnOpenedListener(() => client.emit({ type: "ws.open", ...ref }))
    socket.addOnMessageReceivedListener(((data: unknown) =>
      client.emit({ type: "ws.frame", ...ref, dir: "in", data: frameBody(client, data) })) as never)
    socket.addOnErrorListener(((error: unknown) =>
      client.emit({ type: "ws.error", ...ref, message: describe(error) })) as never)
    socket.addOnClosedListener(() => closed({}))
    return
  }
  if (isStandardSocket(socket)) {
    socket.addEventListener("open", () => client.emit({ type: "ws.open", ...ref }))
    socket.addEventListener("message", (event) =>
      client.emit({
        type: "ws.frame",
        ...ref,
        dir: "in",
        data: frameBody(client, isRecord(event) ? event.data : undefined),
      })
    )
    socket.addEventListener("error", (event) => client.emit({ type: "ws.error", ...ref, message: describe(event) }))
    socket.addEventListener("close", (event) => {
      const info = isRecord(event) ? event : {}
      closed({
        ...(typeof info.code === "number" ? { code: info.code } : {}),
        ...(typeof info.reason === "string" && info.reason !== "" ? { reason: info.reason } : {}),
        ...(typeof info.wasClean === "boolean" ? { wasClean: info.wasClean } : {}),
      })
    })
  }
}

/**
 * True for methods that need `this` bound to the real socket: data properties on the prototype
 * chain, or properties a host object resolves without any descriptor. Own properties and accessors
 * such as `onmessage` return the stored value as is.
 */
const isMethod = (object: object, property: PropertyKey): boolean => {
  if (Object.prototype.hasOwnProperty.call(object, property)) return false
  for (let proto = Object.getPrototypeOf(object); proto; proto = Object.getPrototypeOf(proto)) {
    const descriptor = Object.getOwnPropertyDescriptor(proto, property)
    if (descriptor) return "value" in descriptor
  }
  return true
}

/**
 * Returns a drop-in replacement for a WebSocket class (NitroUI's `nitro-networking` one or the
 * standard one) that reports `ws.*` events. Sockets made while devtools is not started are not
 * observed. `instanceof` and static members keep working.
 */
export const wrapWebSocket = <C extends WebSocketClass>(Original: C): C => {
  function Instrumented(this: unknown, url: string, ...rest: unknown[]): object {
    const socket = new (Original as unknown as new (...args: unknown[]) => object)(url, ...rest)
    const client = activeClient()
    if (!client) return socket
    const ref = { socketId: client.nextSocketId(), url: client.redactor.url(String(url)) }
    const protocols = rest[0]
    client.emit({
      type: "ws.connect",
      ...ref,
      ...(typeof protocols === "string" ? { protocols: [protocols] } : {}),
      ...(Array.isArray(protocols) ? { protocols: protocols.map(String) } : {}),
    })
    let closedByApp = false
    observe(socket, client, ref, () => closedByApp)

    const target = socket as Record<PropertyKey, unknown>
    const send = (data: unknown) => {
      client.emit({ type: "ws.frame", ...ref, dir: "out", data: frameBody(client, data) })
      return (target.send as (data: unknown) => unknown).call(socket, data)
    }
    const close = (...args: unknown[]) => {
      closedByApp = true
      return (target.close as (...args: unknown[]) => unknown).apply(socket, args)
    }
    const bound = new WeakMap<object, unknown>()
    return new Proxy(socket, {
      get(object, property) {
        if (property === "send") return send
        if (property === "close") return close
        const value: unknown = Reflect.get(object, property, object)
        if (typeof value !== "function" || !isMethod(object, property)) return value
        let method = bound.get(value)
        if (!method) {
          method = value.bind(object)
          bound.set(value, method)
        }
        return method
      },
      set: (object, property, value) => Reflect.set(object, property, value, object),
    })
  }
  Instrumented.prototype = Original.prototype
  Object.setPrototypeOf(Instrumented, Original)
  return Instrumented as unknown as C
}
