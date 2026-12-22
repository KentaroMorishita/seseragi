import type { Bytes } from "./bytes"
import {
  bytesFromProvider,
  EntropyReadFailure,
  type Entropy,
  type EntropyError,
  EntropyUnavailable,
} from "./entropy"
import type { EffectContext } from "./effect"
import {
  invokeProviderOperation,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { serviceFailure, serviceSuccess } from "./service"

const errorType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/entropy::EntropyError",
} as const)
const secureBytesContract: ProviderOperationContract =
  /* @__PURE__ */ Object.freeze({
    identity: "std/entropy::Entropy#secureBytes",
    kind: "one-shot",
    input: { kind: "primitive", name: "int" } as const,
    success: { kind: "primitive", name: "bytes" } as const,
    failure: errorType,
  })
const codecs = new ProviderCodecRegistry([
  {
    identity: errorType.identity,
    encode: (value) => value,
    decode: (value) => {
      if (isTag(value, "EntropyUnavailable")) return EntropyUnavailable
      if (isTag(value, "EntropyReadFailure")) return EntropyReadFailure
      throw new TypeError("EntropyError ABI value is invalid")
    },
  },
])

export function createProviderEntropy(loaded: LoadedProviderEntry): Entropy {
  if (loaded.service !== "std/entropy::Entropy") {
    throw new TypeError(
      "resolved provider does not implement std/entropy::Entropy"
    )
  }
  return Object.freeze({
    async secureBytes(size: number, context: EffectContext) {
      if (!Number.isSafeInteger(size) || size <= 0 || size > 1024 * 1024) {
        throw new RangeError("entropy size must be between 1 and 1048576")
      }
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: secureBytesContract,
        entry: loaded.entry,
        input: size,
        codecs,
        context,
      })
      return outcome.kind === "failure"
        ? serviceFailure(outcome.failure as EntropyError)
        : serviceSuccess(bytesFromProvider(success(outcome)) as Bytes)
    },
  })
}

function success(outcome: ProviderBridgeOutcome): unknown {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError("Entropy provider returned an unexpected typed failure")
  }
  return outcome.value
}

function isTag(value: unknown, tag: string): boolean {
  if (typeof value !== "object" || value === null) return false
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null) return false
  const keys = Reflect.ownKeys(value)
  if (keys.length !== 1 || keys[0] !== "tag") return false
  const descriptor = Object.getOwnPropertyDescriptor(value, "tag")
  return descriptor !== undefined && "value" in descriptor && descriptor.value === tag
}
