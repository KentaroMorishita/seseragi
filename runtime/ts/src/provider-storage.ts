import type { EffectContext } from "./effect"
import {
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderLogicalType,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { isScalarText } from "./scalar-text"
import {
  Local,
  Session,
  type Storage,
  type StorageArea,
  type StorageError,
  storageFailure,
  storageJust,
  storageNothing,
  storageSuccess,
} from "./storage"

const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const stringType = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "string",
} as const)
const areaType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/web/storage::StorageArea",
} as const)
const lookupType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/web/storage::StorageLookup",
} as const)
const storageErrorType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/web/storage::StorageError",
} as const)
const stringArrayType = /* @__PURE__ */ Object.freeze({
  kind: "array",
  items: stringType,
} as const)

const record = (
  fields: ReadonlyArray<Readonly<{ name: string; type: ProviderLogicalType }>>
) => Object.freeze({ kind: "record", fields } as const)

const areaAndKeyType = record([
  Object.freeze({ name: "area", type: areaType }),
  Object.freeze({ name: "key", type: stringType }),
])
const setInputType = record([
  Object.freeze({ name: "area", type: areaType }),
  Object.freeze({ name: "key", type: stringType }),
  Object.freeze({ name: "value", type: stringType }),
])

const contract = (
  name: string,
  input: ProviderOperationContract["input"],
  success: ProviderOperationContract["success"]
): ProviderOperationContract =>
  Object.freeze({
    identity: `std/web/storage::Storage#${name}`,
    kind: "one-shot",
    input,
    success,
    failure: storageErrorType,
  })

const getContract = contract("get", areaAndKeyType, lookupType)
const setContract = contract("set", setInputType, unit)
const removeContract = contract("remove", areaAndKeyType, unit)
const clearContract = contract("clear", areaType, unit)
const keysContract = contract("keys", areaType, stringArrayType)

const codecs = new ProviderCodecRegistry([
  {
    identity: areaType.identity,
    encode: (value) => encodeArea(value as StorageArea),
    decode: (value) => decodeArea(value),
  },
  {
    identity: lookupType.identity,
    encode: (value) => value,
    decode: (value) => {
      if (value === null) return storageNothing
      if (typeof value === "string" && isScalarText(value)) {
        return storageJust(value)
      }
      throw new TypeError(
        "storage lookup ABI value must be a string of Unicode scalars or null"
      )
    },
  },
  {
    identity: storageErrorType.identity,
    encode: (value) => value,
    decode: decodeStorageError,
  },
])

export function createProviderStorage(loaded: LoadedProviderEntry): Storage {
  if (loaded.service !== "std/web/storage::Storage") {
    throw new TypeError(
      "resolved provider does not implement std/web/storage::Storage"
    )
  }
  const invoke = (
    operation: ProviderOperationContract,
    input: unknown,
    context: EffectContext
  ) =>
    invokeProviderOperation({
      provider: loaded.provider,
      service: loaded.service,
      operation,
      entry: loaded.entry,
      input,
      codecs,
      context,
    })
  return Object.freeze({
    async get(area, key, context) {
      return outcome(await invoke(getContract, { area, key }, context))
    },
    async set(area, key, value, context) {
      return outcome(await invoke(setContract, { area, key, value }, context))
    },
    async remove(area, key, context) {
      return outcome(await invoke(removeContract, { area, key }, context))
    },
    async clear(area, context) {
      return outcome(await invoke(clearContract, area, context))
    },
    async keys(area, context) {
      return outcome(await invoke(keysContract, area, context))
    },
  })
}

function outcome<Success>(value: ProviderBridgeOutcome) {
  if (value.kind === "defect") throw value.defect
  return value.kind === "failure"
    ? storageFailure(value.failure as StorageError)
    : storageSuccess(value.value as Success)
}

function encodeArea(area: StorageArea): "local" | "session" {
  if (area.tag === "Local") return "local"
  if (area.tag === "Session") return "session"
  throw new TypeError("storage area tag must be Local or Session")
}

function decodeArea(value: unknown): StorageArea {
  if (value === "local") return Local
  if (value === "session") return Session
  throw new TypeError("storage area ABI value must be local or session")
}

function readClosedDataRecord(
  value: unknown,
  keys: ReadonlyArray<string>,
  message: string
): Record<string, unknown> {
  if (typeof value !== "object" || value === null) {
    throw new TypeError(message)
  }
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null) {
    throw new TypeError(message)
  }
  const ownKeys = Reflect.ownKeys(value)
  if (ownKeys.length !== keys.length) {
    throw new TypeError(message)
  }
  const expected = new Set(keys)
  const record = Object.create(null) as Record<string, unknown>
  for (const key of ownKeys) {
    if (typeof key !== "string" || !expected.has(key)) {
      throw new TypeError(message)
    }
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (descriptor === undefined || !("value" in descriptor)) {
      throw new TypeError(message)
    }
    record[key] = descriptor.value
  }
  return record
}

function decodeStorageError(value: unknown): StorageError {
  const error = readClosedDataRecord(
    value,
    ["tag", "value"],
    "storage error ABI value is invalid"
  )
  const tag = error.tag
  if (tag === "StorageQuotaExceeded") {
    const payload = readClosedDataRecord(
      error.value,
      ["area", "key", "message"],
      "storage error ABI value is invalid"
    )
    if (
      typeof payload.key !== "string" ||
      typeof payload.message !== "string"
    ) {
      throw new TypeError("storage error ABI value is invalid")
    }
    return Object.freeze({
      tag,
      value: Object.freeze({
        area: decodeArea(payload.area),
        key: payload.key,
        message: payload.message,
      }),
    })
  }
  if (tag === "StorageSecurityFailure" || tag === "StorageUnavailable") {
    const payload = readClosedDataRecord(
      error.value,
      ["area", "message"],
      "storage error ABI value is invalid"
    )
    if (typeof payload.message !== "string") {
      throw new TypeError("storage error ABI value is invalid")
    }
    return Object.freeze({
      tag,
      value: Object.freeze({
        area: decodeArea(payload.area),
        message: payload.message,
      }),
    })
  }
  throw new TypeError("storage error ABI value is invalid")
}
