import {
  type EffectContext,
  registerResourceFinalizer,
  throwIfCancelled,
  type Unit,
} from "./effect"
import {
  adoptProviderHandle,
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { createProviderWebSocketConnection } from "./provider-websocket"
import { type ServiceResult, serviceSuccess } from "./service"
import {
  type ProviderWebSocketServerOptions,
  type WebSocketErrorTag,
  type WebSocketProviderFailure,
  type WebSocketServer,
  type WebSocketServerHandle,
  webSocketFailure,
} from "./websocket"

const serverHandleType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/websocket/server::ServerHandle",
} as const)
const errorType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/websocket::WebSocketError",
} as const)
const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const never = /* @__PURE__ */ Object.freeze({ kind: "never" } as const)

const listenContract: ProviderOperationContract = /* @__PURE__ */ Object.freeze(
  {
    identity: "std/websocket/server::WebSocketServer#listen",
    kind: "resource",
    input: {
      kind: "named" as const,
      identity: "std/websocket/server::ListenRequest",
    },
    success: serverHandleType,
    failure: errorType,
  }
)
const closeContract: ProviderOperationContract = /* @__PURE__ */ Object.freeze({
  identity: "std/websocket/server::WebSocketServer#closeServer",
  kind: "one-shot",
  input: serverHandleType,
  success: unit,
  failure: never,
})

type ConnectionAttachment = Readonly<{
  token: object
  protocol: string
}>

export function createProviderWebSocketServer(
  loaded: LoadedProviderEntry
): WebSocketServer {
  if (loaded.service !== "std/websocket/server::WebSocketServer") {
    throw new TypeError(
      "resolved provider does not implement std/websocket/server::WebSocketServer"
    )
  }
  const closeStates = new WeakMap<object, Promise<ServiceResult<never, Unit>>>()
  const cleanups = new WeakMap<object, () => void>()
  const closeServer = (
    handle: WebSocketServerHandle
  ): Promise<ServiceResult<never, Unit>> => {
    const current = closeStates.get(handle)
    if (current !== undefined) return current
    const closing = closeResult(
      invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: closeContract,
        entry: loaded.entry,
        input: handle,
        codecs: codecsFor(loaded),
      })
    ).then((closed) => {
      // The scope owns the server until the close completes.
      cleanups.get(handle)?.()
      return closed
    })
    closeStates.set(handle, closing)
    return closing
  }
  return Object.freeze({
    async listen(
      options: ProviderWebSocketServerOptions,
      context: EffectContext
    ) {
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: listenContract,
        entry: loaded.entry,
        input: options,
        codecs: codecsFor(loaded),
        context,
      })
      if (outcome.kind === "defect") throw outcome.defect
      if (outcome.kind === "failure") {
        const error = validateError(outcome.failure)
        return webSocketFailure(error.tag, error.message)
      }
      const handle = outcome.value as WebSocketServerHandle
      const registration = registerResourceFinalizer(context, () =>
        closeServer(handle).then(() => undefined)
      )
      cleanups.set(handle, registration.unregister)
      await registration.ready
      throwIfCancelled(context)
      return serviceSuccess(handle)
    },
    close(server: WebSocketServerHandle) {
      return closeServer(server)
    },
  })
}

function codecsFor(loaded: LoadedProviderEntry): ProviderCodecRegistry {
  return new ProviderCodecRegistry([
    {
      identity: "std/websocket/server::ListenRequest",
      encode(value) {
        return encodeListenRequest(loaded, value)
      },
      decode: (value) => value,
    },
    {
      identity: "std/websocket::WebSocketError",
      encode: (value) => value,
      decode: validateError,
    },
  ])
}

function encodeListenRequest(
  loaded: LoadedProviderEntry,
  value: unknown
): unknown {
  if (typeof value !== "object" || value === null) {
    throw new TypeError("WebSocket server options are invalid")
  }
  const options = value as ProviderWebSocketServerOptions
  if (
    !Number.isSafeInteger(options.port) ||
    options.port < 0 ||
    options.port > 65_535 ||
    (options.hostname !== undefined &&
      (typeof options.hostname !== "string" ||
        options.hostname.length === 0 ||
        options.hostname.trim() !== options.hostname ||
        // biome-ignore lint/suspicious/noControlCharactersInRegex: hostnames must reject control characters
        /[\u0000-\u0020\u007f]/.test(options.hostname))) ||
    typeof options.path !== "string" ||
    !options.path.startsWith("/") ||
    options.path.includes("?") ||
    options.path.includes("#") ||
    typeof options.handler !== "function" ||
    !Array.isArray(options.protocols) ||
    options.protocols.some((protocol) => !validProtocol(protocol)) ||
    new Set(options.protocols).size !== options.protocols.length ||
    typeof options.receiveBuffer !== "object" ||
    options.receiveBuffer === null ||
    !Number.isSafeInteger(options.receiveBuffer.value) ||
    options.receiveBuffer.value <= 0
  ) {
    throw new TypeError("WebSocket server options are invalid")
  }
  const offeredProtocols = Object.freeze([...options.protocols])
  return Object.freeze({
    port: options.port,
    path: options.path,
    protocols: offeredProtocols,
    receiveBuffer: options.receiveBuffer,
    ...(options.hostname === undefined ? {} : { hostname: options.hostname }),
    async handler(value: unknown) {
      const attachment = connectionAttachment(value, offeredProtocols)
      const handle = adoptProviderHandle(
        attachment.token,
        { provider: loaded.provider, service: loaded.service },
        "std/websocket::ConnectionHandle"
      )
      const connection = createProviderWebSocketConnection(
        loaded,
        handle,
        {
          url: "",
          protocols: offeredProtocols,
          receiveBuffer: options.receiveBuffer,
        },
        attachment.protocol
      )
      await options.handler(connection)
    },
  })
}

function connectionAttachment(
  value: unknown,
  offeredProtocols: ReadonlyArray<string>
): ConnectionAttachment {
  if (
    typeof value !== "object" ||
    value === null ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    throw new TypeError("WebSocket server connection attachment is invalid")
  }
  const ownKeys = Reflect.ownKeys(value)
  if (
    ownKeys.length !== 2 ||
    !ownKeys.includes("token") ||
    !ownKeys.includes("protocol")
  ) {
    throw new TypeError("WebSocket server connection attachment is invalid")
  }
  const tokenDescriptor = Object.getOwnPropertyDescriptor(value, "token")
  const protocolDescriptor = Object.getOwnPropertyDescriptor(value, "protocol")
  if (
    tokenDescriptor === undefined ||
    !("value" in tokenDescriptor) ||
    !tokenDescriptor.enumerable ||
    protocolDescriptor === undefined ||
    !("value" in protocolDescriptor) ||
    !protocolDescriptor.enumerable
  ) {
    throw new TypeError("WebSocket server connection attachment is invalid")
  }
  const token = tokenDescriptor.value
  const protocol = protocolDescriptor.value
  if (
    typeof token !== "object" ||
    token === null ||
    typeof protocol !== "string" ||
    (protocol.length > 0 &&
      (!validProtocol(protocol) || !offeredProtocols.includes(protocol)))
  ) {
    throw new TypeError("WebSocket server connection attachment is invalid")
  }
  return { token, protocol }
}

async function closeResult(
  completion: Promise<ProviderBridgeOutcome>
): Promise<ServiceResult<never, Unit>> {
  const outcome = await completion
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError("WebSocket server close returned an impossible failure")
  }
  return serviceSuccess(undefined)
}

function validateError(value: unknown): WebSocketProviderFailure {
  if (
    typeof value !== "object" ||
    value === null ||
    value instanceof Error ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    throw new TypeError("WebSocket failure is invalid")
  }
  const keys = Reflect.ownKeys(value)
  if (
    keys.length !== 2 ||
    keys.some((key) => key !== "tag" && key !== "message")
  ) {
    throw new TypeError("WebSocket failure is invalid")
  }
  const tagDesc = Object.getOwnPropertyDescriptor(value, "tag")
  const messageDesc = Object.getOwnPropertyDescriptor(value, "message")
  if (
    tagDesc === undefined ||
    !("value" in tagDesc) ||
    messageDesc === undefined ||
    !("value" in messageDesc) ||
    !isWebSocketErrorTag(tagDesc.value) ||
    typeof messageDesc.value !== "string"
  ) {
    throw new TypeError("WebSocket failure is invalid")
  }
  return Object.freeze({
    tag: tagDesc.value,
    message: messageDesc.value,
  })
}

function isWebSocketErrorTag(value: unknown): value is WebSocketErrorTag {
  return (
    value === "InvalidWebSocketUrl" ||
    value === "WebSocketConnectionFailed" ||
    value === "WebSocketProtocolMismatch" ||
    value === "WebSocketSendFailed" ||
    value === "WebSocketBufferOverflow" ||
    value === "WebSocketClosed"
  )
}

function validProtocol(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/u.test(value)
  )
}
