import { WebSocket as NitroWebSocket } from "nitro-networking"

import { wrapWebSocket } from "../websocket"

// App imports of `nitro-networking` resolve here in dev builds: everything as is, WebSocket reported.
export * from "nitro-networking"
export const WebSocket = wrapWebSocket(NitroWebSocket)
