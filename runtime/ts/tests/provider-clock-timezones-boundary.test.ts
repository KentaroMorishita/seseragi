import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"
import { createProviderTimeZones } from "../src/provider-timezones"

let nextProviderId = 0

async function runLoadTimeZone(
  result: unknown
) {
  const provider = `test/timezones-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/time::TimeZones",
    targets: ["bun-process"],
    operations: {
      async databaseVersion() {
        return { kind: "success", value: "2026a" }
      },
      async loadTimeZone() {
        return result
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/time::TimeZones",
      target: "bun-process",
      module: "test:timezones",
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  const timeZones = createProviderTimeZones(loaded)
  const execution = createEffectExecution()
  try {
    return await timeZones.loadTimeZone("Asia/Tokyo", execution.context)
  } finally {
    await execution.close()
  }
}

describe("provider-timezones boundary validation", () => {
  test("rejects extra keys, getters, prototypes, and empty/untrimmed fields in TimeZone", async () => {
    const withGetter = {}
    Object.defineProperty(withGetter, "id", {
      enumerable: true,
      get: () => "Asia/Tokyo",
    })
    Object.defineProperty(withGetter, "version", {
      enumerable: true,
      value: "2026a",
    })
    const inherited = Object.create({ id: "Asia/Tokyo", version: "2026a" })

    for (const bad of [
      { id: "Asia/Tokyo", version: "2026a", extra: true },
      withGetter,
      inherited,
      { id: "", version: "2026a" },
      { id: " Asia/Tokyo", version: "2026a" },
      { id: "Asia/Tokyo", version: "2026a " },
    ]) {
      await expect(
        runLoadTimeZone({ kind: "success", value: bad })
      ).rejects.toThrow(/TimeZone provider/)
    }
  })

  test("rejects open or non-data TimeZoneError and version mismatch records", async () => {
    for (const bad of [
      { tag: "UnknownTimeZone", value: "Mars/Olympus", extra: 1 },
      {
        tag: "TimeZoneDatabaseVersionMismatch",
        value: { required: "2026a", actual: "2025a", extra: true },
      },
      Object.create({ tag: "UnknownTimeZone", value: "Mars/Olympus" }),
    ]) {
      await expect(
        runLoadTimeZone({ kind: "failure", failure: bad })
      ).rejects.toThrow(/(TimeZoneError|version mismatch) provider/)
    }
  })

  test("accepts valid closed TimeZone and TimeZoneError records", async () => {
    const ok = await runLoadTimeZone({
      kind: "success",
      value: { id: "Asia/Tokyo", version: "2026a" },
    })
    expect(ok.kind).toBe("success")

    const err = await runLoadTimeZone({
      kind: "failure",
      failure: {
        tag: "TimeZoneDatabaseVersionMismatch",
        value: { required: "2026a", actual: "2025a" },
      },
    })
    expect(err.kind).toBe("failure")
  })
})
