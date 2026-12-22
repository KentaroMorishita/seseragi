import type { Bytes } from "./bytes"
import type { EffectContext } from "./effect"
import {
  bytesFromProvider,
  EmptyRandomIntRange,
  InvalidProbability,
  type Random,
  type RandomRangeError,
} from "./random"
import {
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderLogicalType,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { serviceFailure, serviceSuccess } from "./service"

const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const never = /* @__PURE__ */ Object.freeze({ kind: "never" } as const)
const bool = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "bool",
} as const)
const bytes = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "bytes",
} as const)
const float = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "float",
} as const)
const int = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "int",
} as const)
const string = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "string",
} as const)
const rangeFailure = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/random::RandomRangeError",
} as const)
const intArray = /* @__PURE__ */ Object.freeze({
  kind: "array",
  items: int,
} as const)

const contract = (
  name: string,
  input: ProviderLogicalType,
  success: ProviderLogicalType,
  failure: ProviderLogicalType = never
): ProviderOperationContract =>
  Object.freeze({
    identity: `std/random::Random#${name}`,
    kind: "one-shot",
    input,
    success,
    failure,
  })

const operations = /* @__PURE__ */ Object.freeze({
  algorithmId: contract("algorithmId", unit, string),
  nextBool: contract("nextBool", unit, bool),
  nextInt: contract("nextInt", unit, int),
  intBetween: contract(
    "intBetween",
    {
      kind: "record",
      fields: [
        { name: "lower", type: int },
        { name: "upperExclusive", type: int },
      ],
    },
    int,
    rangeFailure
  ),
  unitFloat: contract("unitFloat", unit, float),
  chance: contract("chance", float, bool, rangeFailure),
  randomBytes: contract("randomBytes", int, bytes),
  chooseIndex: contract("chooseIndex", int, int),
  shuffleIndices: contract("shuffleIndices", int, intArray),
})

const codecs = new ProviderCodecRegistry([
  {
    identity: rangeFailure.identity,
    encode: (value) => value,
    decode: (value) => decodeRangeFailure(value),
  },
])

export function createProviderRandom(loaded: LoadedProviderEntry): Random {
  if (loaded.service !== "std/random::Random") {
    throw new TypeError(
      "resolved provider does not implement std/random::Random"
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
    async algorithmId(context) {
      return success(
        await invoke(operations.algorithmId, undefined, context)
      ) as string
    },
    async nextBool(context) {
      return success(
        await invoke(operations.nextBool, undefined, context)
      ) as boolean
    },
    async nextInt(context) {
      return success(
        await invoke(operations.nextInt, undefined, context)
      ) as number
    },
    async intBetween(lower, upperExclusive, context) {
      const outcome = await invoke(
        operations.intBetween,
        { lower, upperExclusive },
        context
      )
      return outcome.kind === "failure"
        ? serviceFailure(outcome.failure as RandomRangeError)
        : serviceSuccess(success(outcome) as number)
    },
    async unitFloat(context) {
      return success(
        await invoke(operations.unitFloat, undefined, context)
      ) as number
    },
    async chance(probability, context) {
      const outcome = await invoke(operations.chance, probability, context)
      return outcome.kind === "failure"
        ? serviceFailure(outcome.failure as RandomRangeError)
        : serviceSuccess(success(outcome) as boolean)
    },
    async randomBytes(size, context): Promise<Bytes> {
      if (!Number.isSafeInteger(size) || size < 0) {
        throw new RangeError("random byte count must be a non-negative integer")
      }
      return bytesFromProvider(
        success(await invoke(operations.randomBytes, size, context))
      )
    },
    async chooseIndex(length, context) {
      if (!Number.isSafeInteger(length) || length <= 0) {
        throw new RangeError("chooseIndex length must be a positive integer")
      }
      return success(
        await invoke(operations.chooseIndex, length, context)
      ) as number
    },
    async shuffleIndices(length, context) {
      if (!Number.isSafeInteger(length) || length < 0) {
        throw new RangeError(
          "shuffleIndices length must be a non-negative integer"
        )
      }
      return success(
        await invoke(operations.shuffleIndices, length, context)
      ) as ReadonlyArray<number>
    },
  })
}

function success(outcome: ProviderBridgeOutcome): unknown {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError("Random provider returned an unexpected typed failure")
  }
  return outcome.value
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

function decodeRangeFailure(value: unknown): RandomRangeError {
  const tagged = readClosedDataRecord(
    value,
    ["tag", "value"],
    "RandomRangeError ABI value must be a tagged record"
  )
  if (tagged.tag === "InvalidProbability" && typeof tagged.value === "number") {
    return InvalidProbability(tagged.value)
  }
  if (tagged.tag === "EmptyRandomIntRange") {
    const range = readClosedDataRecord(
      tagged.value,
      ["lower", "upperExclusive"],
      "RandomRangeError ABI value is invalid"
    )
    if (
      typeof range.lower === "number" &&
      typeof range.upperExclusive === "number"
    ) {
      return EmptyRandomIntRange({
        lower: range.lower,
        upperExclusive: range.upperExclusive,
      })
    }
  }
  throw new TypeError("RandomRangeError ABI value is invalid")
}
