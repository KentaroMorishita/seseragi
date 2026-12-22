import type { EffectContext } from "./effect"
import {
  createTimeZone,
  TimeZoneDatabaseUnavailable,
  TimeZoneDatabaseVersionMismatch,
  type TimeZone,
  type TimeZoneError,
  type TimeZones,
  UnknownTimeZone,
} from "./time"
import {
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { serviceFailure, serviceSuccess } from "./service"

const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const never = /* @__PURE__ */ Object.freeze({ kind: "never" } as const)
const string = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "string",
} as const)
const timeZone = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/time::TimeZone",
} as const)
const timeZoneError = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/time::TimeZoneError",
} as const)

const databaseVersionContract: ProviderOperationContract =
  /* @__PURE__ */ Object.freeze({
    identity: "std/time::TimeZones#databaseVersion",
    kind: "one-shot",
    input: unit,
    success: string,
    failure: never,
  })

const loadTimeZoneContract: ProviderOperationContract =
  /* @__PURE__ */ Object.freeze({
    identity: "std/time::TimeZones#loadTimeZone",
    kind: "one-shot",
    input: string,
    success: timeZone,
    failure: timeZoneError,
  })

const codecs = new ProviderCodecRegistry([
  {
    identity: timeZone.identity,
    encode: (value) => value,
    decode: (value) => {
      const record = providerRecord(value, "TimeZone", ["id", "version"])
      if (
        typeof record.id !== "string" ||
        typeof record.version !== "string" ||
        record.id.length === 0 ||
        record.id.trim() !== record.id ||
        record.version.length === 0 ||
        record.version.trim() !== record.version
      ) {
        throw new TypeError("TimeZone provider value requires id and version")
      }
      return createTimeZone(record.id, record.version)
    },
  },
  {
    identity: timeZoneError.identity,
    encode: (value) => value,
    decode: decodeTimeZoneError,
  },
])

export function createProviderTimeZones(
  loaded: LoadedProviderEntry
): TimeZones {
  if (loaded.service !== "std/time::TimeZones") {
    throw new TypeError(
      "resolved provider does not implement std/time::TimeZones"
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
    async databaseVersion(context) {
      return success(
        await invoke(databaseVersionContract, undefined, context)
      ) as string
    },
    async loadTimeZone(id, context) {
      const outcome = await invoke(loadTimeZoneContract, id, context)
      return outcome.kind === "failure"
        ? serviceFailure(outcome.failure as TimeZoneError)
        : serviceSuccess(success(outcome) as TimeZone)
    },
  })
}

function decodeTimeZoneError(value: unknown): TimeZoneError {
  const record = providerRecord(value, "TimeZoneError", ["tag", "value"])
  switch (record.tag) {
    case "UnknownTimeZone":
      if (typeof record.value !== "string") break
      return UnknownTimeZone(record.value)
    case "TimeZoneDatabaseUnavailable":
      if (typeof record.value !== "string") break
      return TimeZoneDatabaseUnavailable(record.value)
    case "TimeZoneDatabaseVersionMismatch": {
      const detail = providerRecord(record.value, "version mismatch", [
        "required",
        "actual",
      ])
      if (
        typeof detail.required !== "string" ||
        typeof detail.actual !== "string"
      ) {
        break
      }
      return TimeZoneDatabaseVersionMismatch({
        required: detail.required,
        actual: detail.actual,
      })
    }
  }
  throw new TypeError("TimeZone provider failure is invalid")
}

function providerRecord(
  value: unknown,
  description: string,
  keys: ReadonlyArray<string>
): Record<string, unknown> {
  if (
    typeof value !== "object" ||
    value === null ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    throw new TypeError(`${description} provider value must be a record`)
  }
  const actual = Reflect.ownKeys(value)
  if (
    actual.length !== keys.length ||
    actual.some((key) => typeof key !== "string" || !keys.includes(key))
  ) {
    throw new TypeError(`${description} provider record shape is invalid`)
  }
  const record: Record<string, unknown> = {}
  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (
      descriptor === undefined ||
      !("value" in descriptor) ||
      !descriptor.enumerable
    ) {
      throw new TypeError(
        `${description} provider fields must be enumerable data values`
      )
    }
    record[key] = descriptor.value
  }
  return record
}

function success(outcome: ProviderBridgeOutcome): unknown {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError("TimeZones provider returned an unexpected failure")
  }
  return outcome.value
}
