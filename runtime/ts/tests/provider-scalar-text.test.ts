import { afterEach, describe, expect, test } from "bun:test"
import {
  type BrowserStorageHost,
  createBrowserStorageProvider,
} from "../src/browser/provider-storage"
import { run } from "../src/effect"
import { invokeProviderOperation, ProviderCodecRegistry } from "../src/provider"
import { ProviderPackageLoader } from "../src/provider-package"
import { createProviderStorage } from "../src/provider-storage"
import { clear, get, keys, Local } from "../src/storage"

const text = { kind: "primitive", name: "string" } as const

const loaders: ProviderPackageLoader[] = []
afterEach(async () => {
  for (const loader of loaders.splice(0)) await loader.shutdown()
})

async function storage(entries: ReadonlyArray<readonly [string, string]>) {
  const area = new Map(entries)
  const host: BrowserStorageHost = {
    get: (_area, key) => area.get(key) ?? null,
    set: (_area, key, value) => void area.set(key, value),
    remove: (_area, key) => void area.delete(key),
    clear: () => area.clear(),
    keys: () => [...area.keys()],
  }
  const provider = "seseragi/runtime-browser#storage"
  const loader = new ProviderPackageLoader("browser", [
    {
      provider,
      service: "std/web/storage::Storage",
      target: "browser",
      module: "fixture/runtime-browser/storage",
      exportName: "provider",
      loadMode: "lazy",
      importModule: async () => ({
        provider: createBrowserStorageProvider(host),
      }),
    },
  ])
  loaders.push(loader)
  const loaded = await loader.load(provider)
  return { area, environment: { storage: createProviderStorage(loaded) } }
}

describe("stored text with a lone surrogate", () => {
  test("get fails instead of returning it or Nothing", async () => {
    const { environment } = await storage([["key", "a\uDC00b"]])
    expect(await run(get(Local, "key"), environment)).toEqual({
      kind: "failure",
      error: {
        tag: "StorageUnavailable",
        value: {
          area: Local,
          message: "stored value contains a lone surrogate",
        },
      },
    } as never)
  })

  test("keys leaves the key out and clear removes it", async () => {
    const { area, environment } = await storage([
      ["bad\uD800", "x"],
      ["😀\0", ""],
    ])
    expect(await run(keys(Local), environment)).toEqual({
      kind: "success",
      value: ["😀\0"],
    } as never)
    await run(clear(Local), environment)
    expect(area.size).toBe(0)
  })

  test("valid text is read as it is", async () => {
    const { environment } = await storage([
      ["pair", "\uFEFF😀\0"],
      ["empty", ""],
    ])
    expect(await run(get(Local, "pair"), environment)).toMatchObject({
      value: { tag: "Just", value: "\uFEFF😀\0" },
    })
    expect(await run(get(Local, "empty"), environment)).toMatchObject({
      value: { tag: "Just", value: "" },
    })
  })
})

describe("provider boundary text", () => {
  const invoke = (result: unknown, input = "ok") =>
    invokeProviderOperation({
      provider: "test/provider#text",
      service: "test::Text",
      operation: {
        identity: "test::Text#read",
        kind: "one-shot",
        input: text,
        success: text,
        failure: {
          kind: "record",
          fields: [
            { name: "message", type: text },
            { name: "notes", type: { kind: "array", items: text } },
          ],
        },
      },
      entry: { read: async () => result },
      input,
      codecs: new ProviderCodecRegistry([]),
    } as unknown as Parameters<typeof invokeProviderOperation>[0])

  test("a lone surrogate is a defect in both directions", async () => {
    const good = { kind: "success", value: "😀" }
    expect((await invoke(good)).kind).toBe("success")
    expect((await invoke({ ...good, value: "\uD800" })).kind).toBe("defect")
    expect((await invoke(good, "\uDC00")).kind).toBe("defect")
  })

  test("a failure keeps its kind and has the text repaired", async () => {
    const failure = { message: "bad \uD800 name", notes: ["😀", "\uDC00"] }
    expect(await invoke({ kind: "failure", failure })).toEqual({
      kind: "failure",
      failure: { message: "bad \uFFFD name", notes: ["😀", "\uFFFD"] },
    } as never)
  })
})
