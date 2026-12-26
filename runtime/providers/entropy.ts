import {
  providerRuntimeAbi,
  type ProviderResult,
} from "@seseragi/runtime/provider"
import {
  defineProviderPackage,
  type ProviderPackageEntry,
  type ProviderRuntimeTarget,
} from "@seseragi/runtime/provider-package"

export type EntropyHost = Readonly<{
  available?: () => boolean
  fill: (values: Uint8Array) => void
}>

// The Web Crypto standard refuses to fill more than this in one call.
const maxFillBytes = 65_536

export function createEntropyProvider(
  identity: string,
  targets: readonly ProviderRuntimeTarget[],
  host: EntropyHost
): ProviderPackageEntry {
  return defineProviderPackage({
    abi: providerRuntimeAbi,
    provider: identity,
    service: "std/entropy::Entropy",
    targets,
    operations: {
      async secureBytes(value) {
        if (typeof value !== "number" || !Number.isSafeInteger(value)) {
          throw new TypeError("Entropy byte size must be a safe integer")
        }
        if (host.available?.() === false) {
          return failure({ tag: "EntropyUnavailable" })
        }
        const bytes = new Uint8Array(value)
        try {
          for (let start = 0; start < bytes.length; start += maxFillBytes) {
            host.fill(bytes.subarray(start, start + maxFillBytes))
          }
          return success(bytes)
        } catch {
          return failure({ tag: "EntropyReadFailure" })
        }
      },
    },
  })
}

function success(value: unknown): ProviderResult {
  return { kind: "success", value }
}

function failure(value: unknown): ProviderResult {
  return { kind: "failure", failure: value }
}
