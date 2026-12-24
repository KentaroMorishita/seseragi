import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import {
  createWebSocketClientProvider,
  type WebSocketHostConstructor,
} from "@seseragi/runtime/websocket-host-provider"

const create = () =>
  createWebSocketClientProvider(
    "seseragi/runtime-node#websocket-client",
    "node-process",
    globalThis.WebSocket as unknown as WebSocketHostConstructor
  )

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)
