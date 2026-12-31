import { compareStringScalars } from "../equality"
import { providerRuntimeAbi } from "../provider"
import {
  defineProviderPackage,
  type ProviderPackageEntry,
} from "../provider-package"
import { isScalarText } from "../scalar-text"

export type BrowserStorageArea = "local" | "session"

export type BrowserStorageHost = Readonly<{
  get: (area: BrowserStorageArea, key: string) => string | null
  set: (area: BrowserStorageArea, key: string, value: string) => void
  remove: (area: BrowserStorageArea, key: string) => void
  clear: (area: BrowserStorageArea) => void
  keys: (area: BrowserStorageArea) => ReadonlyArray<string>
}>

export function createWindowStorageHost(
  windowHost?: Window
): BrowserStorageHost {
  const live = (): Window => {
    const selected = windowHost ?? globalThis.window
    if (selected === undefined) {
      throw new Error("browser storage host is unavailable")
    }
    return selected
  }
  const select = (area: BrowserStorageArea): Storage =>
    area === "local" ? live().localStorage : live().sessionStorage
  return Object.freeze({
    get: (area, key) => select(area).getItem(key),
    set: (area, key, value) => select(area).setItem(key, value),
    remove: (area, key) => select(area).removeItem(key),
    clear: (area) => select(area).clear(),
    keys: (area) => {
      const storage = select(area)
      const keys: string[] = []
      for (let index = 0; index < storage.length; index += 1) {
        const key = storage.key(index)
        if (key !== null) keys.push(key)
      }
      return Object.freeze(keys.sort(compareStringScalars))
    },
  })
}

export function createNamespacedStorageHost(
  host: BrowserStorageHost,
  namespace: string
): BrowserStorageHost {
  if (namespace.length === 0) {
    throw new TypeError("storage namespace must not be empty")
  }
  const namespaced = (key: string): string => `${namespace}${key}`
  return Object.freeze({
    get: (area, key) => host.get(area, namespaced(key)),
    set: (area, key, value) => host.set(area, namespaced(key), value),
    remove: (area, key) => host.remove(area, namespaced(key)),
    clear: (area) => {
      for (const key of host.keys(area)) {
        if (key.startsWith(namespace)) host.remove(area, key)
      }
    },
    keys: (area) =>
      Object.freeze(
        host
          .keys(area)
          .filter((key) => key.startsWith(namespace))
          .map((key) => key.slice(namespace.length))
          .sort(compareStringScalars)
      ),
  })
}

export function createBudgetedStorageHost(
  host: BrowserStorageHost,
  maxCodeUnits: number,
  entryOverhead = 0
): BrowserStorageHost {
  if (!Number.isSafeInteger(maxCodeUnits) || maxCodeUnits <= 0) {
    throw new TypeError("storage budget must be a positive safe integer")
  }
  if (!Number.isSafeInteger(entryOverhead) || entryOverhead < 0) {
    throw new TypeError(
      "storage entry overhead must be a safe non-negative integer"
    )
  }
  const entryUsage = (key: string, value: string): number =>
    entryOverhead + key.length + value.length
  const usage = (area: BrowserStorageArea): number => {
    let total = 0
    for (const key of host.keys(area)) {
      const value = host.get(area, key)
      if (value !== null) total += entryUsage(key, value)
    }
    return total
  }
  return Object.freeze({
    get: host.get,
    set: (area, key, value) => {
      const previous = host.get(area, key)
      const projected =
        usage(area) -
        (previous === null ? 0 : entryUsage(key, previous)) +
        entryUsage(key, value)
      if (projected > maxCodeUnits) {
        const error = new Error(
          `storage application budget exceeded (${maxCodeUnits} UTF-16 code units)`
        )
        error.name = "QuotaExceededError"
        throw error
      }
      host.set(area, key, value)
    },
    remove: host.remove,
    clear: host.clear,
    keys: host.keys,
  })
}

export function createBrowserStorageProvider(
  host: BrowserStorageHost = createWindowStorageHost()
): ProviderPackageEntry {
  return defineProviderPackage({
    abi: providerRuntimeAbi,
    provider: "seseragi/runtime-browser#storage",
    service: "std/web/storage::Storage",
    targets: ["browser"],
    operations: {
      async get(input) {
        const parsed = areaAndKey(input)
        if (parsed instanceof Error) return Promise.reject(parsed)
        try {
          const value = host.get(parsed.area, parsed.key)
          // Another script of the origin can store any JavaScript string.
          if (value !== null && !isScalarText(value)) {
            throw new Error("stored value contains a lone surrogate")
          }
          return { kind: "success", value }
        } catch (cause) {
          return {
            kind: "failure",
            failure: hostFailure(parsed.area, undefined, cause),
          }
        }
      },
      async set(input) {
        const parsed = areaKeyAndValue(input)
        if (parsed instanceof Error) return Promise.reject(parsed)
        try {
          host.set(parsed.area, parsed.key, parsed.value)
          return { kind: "success", value: undefined }
        } catch (cause) {
          return {
            kind: "failure",
            failure: hostFailure(parsed.area, parsed.key, cause),
          }
        }
      },
      async remove(input) {
        const parsed = areaAndKey(input)
        if (parsed instanceof Error) return Promise.reject(parsed)
        try {
          host.remove(parsed.area, parsed.key)
          return { kind: "success", value: undefined }
        } catch (cause) {
          return {
            kind: "failure",
            failure: hostFailure(parsed.area, undefined, cause),
          }
        }
      },
      async clear(input) {
        const area = storageArea(input)
        if (area instanceof Error) return Promise.reject(area)
        try {
          host.clear(area)
          return { kind: "success", value: undefined }
        } catch (cause) {
          return {
            kind: "failure",
            failure: hostFailure(area, undefined, cause),
          }
        }
      },
      async keys(input) {
        const area = storageArea(input)
        if (area instanceof Error) return Promise.reject(area)
        try {
          // No String names such a key, so no other operation could use it.
          return {
            kind: "success",
            value: host.keys(area).filter(isScalarText),
          }
        } catch (cause) {
          return {
            kind: "failure",
            failure: hostFailure(area, undefined, cause),
          }
        }
      },
    },
  })
}

function storageArea(value: unknown): BrowserStorageArea | TypeError {
  return value === "local" || value === "session"
    ? value
    : new TypeError("storage area must be local or session")
}

function readClosedInputRecord(
  value: unknown,
  keys: ReadonlyArray<string>,
  message: string
): Record<string, unknown> | TypeError {
  if (typeof value !== "object" || value === null) return new TypeError(message)
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null)
    return new TypeError(message)
  const ownKeys = Reflect.ownKeys(value)
  if (ownKeys.length !== keys.length) return new TypeError(message)
  const expected = new Set(keys)
  const record = Object.create(null) as Record<string, unknown>
  for (const key of ownKeys) {
    if (typeof key !== "string" || !expected.has(key)) {
      return new TypeError(message)
    }
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (descriptor === undefined || !("value" in descriptor)) {
      return new TypeError(message)
    }
    record[key] = descriptor.value
  }
  return record
}

function areaAndKey(
  value: unknown
): Readonly<{ area: BrowserStorageArea; key: string }> | TypeError {
  const record = readClosedInputRecord(
    value,
    ["area", "key"],
    "storage input must contain area and key"
  )
  if (record instanceof Error) return record
  const area = storageArea(record.area)
  if (area instanceof Error) return area
  if (typeof record.key !== "string") {
    return new TypeError("storage key must be a string")
  }
  return Object.freeze({ area, key: record.key })
}

function areaKeyAndValue(
  input: unknown
):
  | Readonly<{ area: BrowserStorageArea; key: string; value: string }>
  | TypeError {
  const record = readClosedInputRecord(
    input,
    ["area", "key", "value"],
    "storage input must contain area, key, and value"
  )
  if (record instanceof Error) return record
  const area = storageArea(record.area)
  if (area instanceof Error) return area
  if (typeof record.key !== "string") {
    return new TypeError("storage key must be a string")
  }
  if (typeof record.value !== "string") {
    return new TypeError("storage value must be a string")
  }
  return Object.freeze({ area, key: record.key, value: record.value })
}

function hostFailure(
  area: BrowserStorageArea,
  key: string | undefined,
  cause: unknown
) {
  const name = hostFailureProperty(cause, "name", "")
  const message = hostFailureProperty(cause, "message", "storage failed")
  if (
    key !== undefined &&
    (name === "QuotaExceededError" || name === "NS_ERROR_DOM_QUOTA_REACHED")
  ) {
    return Object.freeze({
      tag: "StorageQuotaExceeded" as const,
      value: Object.freeze({ area, key, message }),
    })
  }
  return Object.freeze({
    tag:
      name === "SecurityError"
        ? ("StorageSecurityFailure" as const)
        : ("StorageUnavailable" as const),
    value: Object.freeze({ area, message }),
  })
}

function hostFailureProperty(
  cause: unknown,
  property: "name" | "message",
  fallback: string
): string {
  if (
    (typeof cause !== "object" && typeof cause !== "function") ||
    cause === null
  ) {
    return fallback
  }
  try {
    const value = Reflect.get(cause, property)
    return typeof value === "string" ? value : fallback
  } catch {
    return fallback
  }
}

export const provider = createBrowserStorageProvider()
