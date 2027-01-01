import { describe, expect, test } from "bun:test"
import { createPostgresProvider } from "../../providers/postgres/adapter"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import { createProviderEntropy } from "../src/provider-entropy"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"
import { createProviderPostgres } from "../src/provider-postgres"
import { createProviderRandom } from "../src/provider-random"

let nextProviderId = 0

async function loadService(
  service: string,
  operations: Record<string, (...args: unknown[]) => unknown>
) {
  const provider = `test/bounds-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service,
    targets: ["bun-process"],
    operations,
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service,
      target: "bun-process",
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  return await loader.load(provider)
}

describe("provider integer bound checks", () => {
  test("provider-entropy rejects non-positive, fractional, and oversized sizes", async () => {
    const loaded = await loadService("std/entropy::Entropy", {
      async secureBytes() {
        return { kind: "success", value: new Uint8Array([1]) }
      },
    })
    const entropy = createProviderEntropy(loaded)
    const execution = createEffectExecution()
    try {
      for (const bad of [0, -1, 1.5, Number.NaN, 1024 * 1024 + 1]) {
        await expect(
          entropy.secureBytes(bad as never, execution.context)
        ).rejects.toThrow(RangeError)
      }
      const ok = await entropy.secureBytes(1 as never, execution.context)
      expect(ok.kind).toBe("success")
    } finally {
      await execution.close()
    }
  })

  test("provider-postgres returns the adapter failure for invalid fetch limits", async () => {
    const loaded = await loadService("seseragi/postgres::Postgres", {
      async openPool() {
        return { kind: "success", value: { id: 1 } }
      },
      async openCursor() {
        return { kind: "success", value: { id: 2 } }
      },
      async fetch(input) {
        const { limit } = input as { limit: number }
        if (Number.isSafeInteger(limit) && limit > 0) {
          return { kind: "success", value: [] }
        }
        return {
          kind: "failure",
          failure: {
            tag: "QueryFailed",
            operation: "fetch",
            code: "",
            message: "PostgreSQL cursor fetch limit is invalid",
          },
        }
      },
      async closeCursor() {
        return { kind: "success", value: undefined }
      },
      async closePool() {
        return { kind: "success", value: undefined }
      },
    })
    const pg = createProviderPostgres(loaded)
    const execution = createEffectExecution()
    try {
      const pool = await pg.openPool(
        { connectionString: "postgres://localhost/db", maxConnections: 1 },
        execution.context
      )
      if (pool.kind !== "success") throw new Error("expected pool")
      const cursor = await pg.openCursor(
        pool.value,
        { text: "select 1", values: [] },
        execution.context
      )
      if (cursor.kind !== "success") throw new Error("expected cursor")
      for (const bad of [0, -5]) {
        const result = await pg.fetch(cursor.value, bad, execution.context)
        expect(result).toMatchObject({
          kind: "failure",
          error: { tag: "DriverFailure", value: { operation: "fetch" } },
        })
      }
      const ok = await pg.fetch(cursor.value, 1, execution.context)
      expect(ok.kind).toBe("success")
    } finally {
      await execution.close()
    }
  })

  test("provider-random rejects invalid counts and lengths", async () => {
    const loaded = await loadService("std/random::Random", {
      async randomBytes() {
        return { kind: "success", value: new Uint8Array() }
      },
      async chooseIndex() {
        return { kind: "success", value: 0 }
      },
      async shuffleIndices() {
        return { kind: "success", value: [] }
      },
    })
    const random = createProviderRandom(loaded)
    const execution = createEffectExecution()
    try {
      for (const bad of [-1, 1.5, Number.NaN]) {
        await expect(
          random.randomBytes(bad as never, execution.context)
        ).rejects.toThrow(RangeError)
        await expect(
          random.shuffleIndices(bad, execution.context)
        ).rejects.toThrow(RangeError)
      }
      for (const bad of [0, -1, 1.5, Number.NaN]) {
        await expect(
          random.chooseIndex(bad, execution.context)
        ).rejects.toThrow(RangeError)
      }
      expect(
        (await random.randomBytes(0 as never, execution.context)).length
      ).toBe(0)
      expect(await random.chooseIndex(1, execution.context)).toBe(0)
      expect(await random.shuffleIndices(0, execution.context)).toEqual([])
    } finally {
      await execution.close()
    }
  })

  test("postgres adapter rejects maxConnections above 2147483647", async () => {
    const adapter = createPostgresProvider({
      createPool() {
        return {
          connect: async () => {
            throw new Error("unused")
          },
          query: async () => ({ rows: [], rowCount: 0, command: "SELECT" }),
          end: async () => {},
        }
      },
      openCursor() {
        throw new Error("unused")
      },
    })
    const openPool = (adapter as unknown as {
      openPool: (input: unknown) => Promise<{ kind: string }>
    }).openPool
    for (const bad of [0, -1, 1.5, 2_147_483_648]) {
      const result = await openPool({
        connectionString: "postgres://localhost/db",
        maxConnections: bad,
      })
      expect(result.kind).toBe("failure")
    }
    const ok = await openPool({
      connectionString: "postgres://localhost/db",
      maxConnections: 2_147_483_647,
    })
    expect(ok.kind).toBe("success")
  })
})
