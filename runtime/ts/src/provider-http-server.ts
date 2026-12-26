import {
  type EffectContext,
  registerResourceFinalizer,
  throwIfCancelled,
  type Unit,
} from "./effect"
import {
  type HttpServer,
  type HttpServerError,
  type HttpServerHandle,
  type ProviderHttpServerOptions,
  httpServerFailure,
  httpServerSuccess,
} from "./http-server"
import {
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import type { ServiceResult } from "./service"

const listenRequest = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/http/server::ListenRequest",
} as const)
const serverHandle = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/http/server::ServerHandle",
} as const)
const serverError = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/http/server::ServerError",
} as const)
const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const never = /* @__PURE__ */ Object.freeze({ kind: "never" } as const)

const listenContract: ProviderOperationContract = /* @__PURE__ */ Object.freeze(
  {
    identity: "std/http/server::HttpServer#listen",
    kind: "resource",
    input: listenRequest,
    success: serverHandle,
    failure: serverError,
  }
)

const closeContract: ProviderOperationContract = /* @__PURE__ */ Object.freeze({
  identity: "std/http/server::HttpServer#close",
  kind: "one-shot",
  input: serverHandle,
  success: unit,
  failure: never,
})

const codecs = new ProviderCodecRegistry([
  {
    identity: listenRequest.identity,
    encode: validateOptions,
    decode: (value) => value,
  },
  {
    identity: serverError.identity,
    encode: (value) => value,
    decode: decodeServerError,
  },
])

export function createProviderHttpServer(
  loaded: LoadedProviderEntry
): HttpServer {
  if (loaded.service !== "std/http/server::HttpServer") {
    throw new TypeError(
      "resolved provider does not implement std/http/server::HttpServer"
    )
  }
  type ServerState = {
    readonly handle: HttpServerHandle
    unregisterCleanup: () => void
    closeCompletion?: Promise<ServiceResult<never, Unit>>
  }
  const servers = new WeakMap<object, ServerState>()
  const closeState = (
    state: ServerState
  ): Promise<ServiceResult<never, Unit>> => {
    state.closeCompletion ??= (async () => {
      const result = closeResult(
        await invokeProviderOperation({
          provider: loaded.provider,
          service: loaded.service,
          operation: closeContract,
          entry: loaded.entry,
          input: state.handle,
          codecs,
        })
      )
      // Keep the scope's owner until close completes so overlapping
      // cancellation waits and close defects remain observable.
      state.unregisterCleanup()
      return result
    })()
    return state.closeCompletion
  }
  return Object.freeze({
    async listen(options: ProviderHttpServerOptions, context: EffectContext) {
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: listenContract,
        entry: loaded.entry,
        input: options,
        codecs,
        context,
      })
      if (outcome.kind === "defect") throw outcome.defect
      if (outcome.kind === "failure") {
        return httpServerFailure(outcome.failure as HttpServerError)
      }
      const handle = outcome.value as HttpServerHandle
      const state: ServerState = {
        handle,
        unregisterCleanup: () => undefined,
      }
      servers.set(handle, state)
      const registration = registerResourceFinalizer(context, () =>
        closeState(state).then(() => undefined)
      )
      state.unregisterCleanup = registration.unregister
      await registration.ready
      throwIfCancelled(context)
      return httpServerSuccess(handle)
    },
    async close(server: HttpServerHandle, context: EffectContext) {
      const state = servers.get(server)
      if (state !== undefined) return closeState(state)
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: closeContract,
        entry: loaded.entry,
        input: server,
        codecs,
        context,
      })
      return closeResult(outcome)
    },
  })
}

function closeResult(outcome: ProviderBridgeOutcome) {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError("HttpServer close returned an impossible failure")
  }
  return httpServerSuccess(outcome.value as Unit)
}

function validateOptions(value: unknown): ProviderHttpServerOptions {
  if (typeof value !== "object" || value === null) {
    throw new TypeError("HTTP server options must be an object")
  }
  const options = value as ProviderHttpServerOptions
  if (
    !Number.isSafeInteger(options.port) ||
    options.port < 0 ||
    options.port > 65_535 ||
    typeof options.handler !== "function" ||
    (options.hostname !== undefined &&
      (typeof options.hostname !== "string" ||
        options.hostname.length === 0 ||
        options.hostname.trim() !== options.hostname ||
        [...options.hostname].some(
          (character) => character <= " " || character === "\u007f"
        )))
  ) {
    throw new TypeError("HTTP server options are invalid")
  }
  return Object.freeze({
    port: options.port,
    handler: options.handler,
    ...(options.hostname === undefined ? {} : { hostname: options.hostname }),
  })
}

function decodeServerError(value: unknown): HttpServerError {
  if (
    typeof value !== "object" ||
    value === null ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    throw new TypeError("HTTP server failure is invalid")
  }
  const ownKeys = Reflect.ownKeys(value)
  if (
    ownKeys.length !== 2 ||
    ownKeys.some((key) => key !== "tag" && key !== "message")
  ) {
    throw new TypeError("HTTP server failure is invalid")
  }
  const tagDesc = Object.getOwnPropertyDescriptor(value, "tag")
  const messageDesc = Object.getOwnPropertyDescriptor(value, "message")
  if (
    tagDesc === undefined ||
    !("value" in tagDesc) ||
    messageDesc === undefined ||
    !("value" in messageDesc) ||
    tagDesc.value !== "HttpServerUnavailable" ||
    typeof messageDesc.value !== "string"
  ) {
    throw new TypeError("HTTP server failure is invalid")
  }
  return Object.freeze({
    tag: "HttpServerUnavailable",
    message: messageDesc.value,
  })
}
