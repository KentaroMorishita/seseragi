import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderNavigation } from "../src/provider-navigation"
import { createProviderStorage } from "../src/provider-storage"
import { Local, type StorageArea } from "../src/storage"

const makeStorage = (failure: unknown) =>
  createProviderStorage({
    provider: "acme/storage#s",
    service: "std/web/storage::Storage",
    entry: {
      get: async () => ({ kind: "failure", failure }),
      set: async () => ({ kind: "failure", failure }),
      remove: async () => ({ kind: "failure", failure }),
      clear: async () => ({ kind: "failure", failure }),
      keys: async () => ({ kind: "failure", failure }),
    },
  })

const makeNavigation = (failure: unknown) =>
  createProviderNavigation({
    provider: "acme/nav#n",
    service: "std/web/navigation::Navigation",
    entry: {
      current: async () => ({ kind: "failure", failure }),
      push: async () => ({ kind: "failure", failure }),
      replace: async () => ({ kind: "failure", failure }),
      back: async () => ({ kind: "failure", failure }),
      forward: async () => ({ kind: "failure", failure }),
      nextChange: async () => ({ kind: "failure", failure }),
    },
  })

describe("provider-storage & provider-navigation closed error validation (#1973)", () => {
  test("storage rejects invalid area tag and extra/inherited error properties", async () => {
    const ctx = createEffectExecution().context
    const storageOk = makeStorage({
      tag: "StorageUnavailable",
      value: { area: "local", message: "off" },
    })
    const okResult = await storageOk.get(Local, "k", ctx)
    expect(okResult.kind).toBe("failure")

    await expect(
      storageOk.get({ tag: "Bogus" } as unknown as StorageArea, "k", ctx)
    ).rejects.toThrow()

    const withExtra = makeStorage({
      tag: "StorageUnavailable",
      value: { area: "local", message: "off", extra: true },
    })
    await expect(withExtra.get(Local, "k", ctx)).rejects.toThrow()

    const inherited = Object.create({ tag: "StorageUnavailable" })
    inherited.value = { area: "local", message: "off" }
    await expect(makeStorage(inherited).get(Local, "k", ctx)).rejects.toThrow()
  })

  test("navigation rejects extra and inherited error properties", async () => {
    const ctx = createEffectExecution().context
    const ok = await makeNavigation({
      tag: "CrossOriginNavigation",
      value: { expected: "https://a.example", actual: "https://b.example" },
    }).current(ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeNavigation({
        tag: "CrossOriginNavigation",
        value: {
          expected: "https://a.example",
          actual: "https://b.example",
          extra: 1,
        },
      }).current(ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ expected: "https://a.example" })
    inherited.actual = "https://b.example"
    await expect(
      makeNavigation({ tag: "CrossOriginNavigation", value: inherited }).current(
        ctx
      )
    ).rejects.toThrow()
  })
})
