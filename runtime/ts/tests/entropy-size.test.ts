import { afterEach, expect, spyOn, test } from "bun:test"
import { provider as browser } from "../../providers/browser/entropy"
import { provider as bun } from "../../providers/bun/entropy"
import { provider as workers } from "../../providers/workers/entropy"
import {
  type ProviderPackageEntry,
  ProviderPackageLoader,
  type ProviderRuntimeTarget,
} from "../src/provider-package"

const getRandomValues = globalThis.crypto.getRandomValues.bind(
  globalThis.crypto
)
let restore: (() => void) | undefined
afterEach(() => restore?.())

const hosts: readonly [ProviderRuntimeTarget, string, ProviderPackageEntry][] =
  [
    ["browser", "seseragi/runtime-browser#entropy", browser],
    ["workers", "seseragi/runtime-workers#entropy", workers],
    ["bun-process", "seseragi/runtime-bun#entropy", bun],
  ]

// Bun fills any size, but the Web Crypto standard allows 65536 bytes per call.
test.each(hosts)(
  "%s: secureBytes fills every size up to 1 MiB",
  async (target, identity, entry) => {
    const spy = spyOn(globalThis.crypto, "getRandomValues").mockImplementation(
      ((values: Uint8Array) => {
        if (values.byteLength > 65_536) {
          throw new DOMException("too many bytes", "QuotaExceededError")
        }
        return getRandomValues(values)
      }) as typeof globalThis.crypto.getRandomValues
    )
    restore = () => spy.mockRestore()
    const loader = new ProviderPackageLoader(target, [
      {
        provider: identity,
        service: "std/entropy::Entropy",
        target,
        module: "test:entropy",
        exportName: "default",
        importModule: async () => ({ default: entry }),
      },
    ])
    try {
      const loaded = await loader.load(identity)
      for (const size of [1, 65_536, 65_537, 1_048_576]) {
        const result = await loaded.entry.secureBytes?.(size)
        if (result?.kind !== "success") throw new Error(`${size}: failed`)
        const bytes = result.value as Uint8Array
        expect(bytes.length).toBe(size)
        if (size > 1) expect(bytes.subarray(-64).some((b) => b > 0)).toBe(true)
      }
    } finally {
      await loader.shutdown()
    }
  }
)
