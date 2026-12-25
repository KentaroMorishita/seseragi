import { describe, expect, test } from "bun:test"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
  ProviderPackageDefect,
  ProviderPackageLoader,
  type ProviderSourceLocation,
} from "../src/provider-package"

function makeLoader(source: unknown) {
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider: "test/pkg-source",
    service: "test/service::Service",
    targets: ["bun-process"],
    operations: {},
  })
  return new ProviderPackageLoader("bun-process", [
    {
      provider: "test/pkg-source",
      service: "test/service::Service",
      target: "bun-process",
      module: "test:pkg-source",
      exportName: "default",
      source: source as ProviderSourceLocation,
      importModule: async () => ({ default: entry }),
    },
  ])
}

describe("provider-package validateSource", () => {
  test("rejects null, non-string path, whitespace-only path, and control chars", () => {
    for (const badSource of [
      null,
      { path: 123, start: 0, end: 1 },
      { path: "   ", start: 0, end: 1 },
      { path: "a\0b.ssr", start: 0, end: 1 },
      { path: "a\nb.ssr", start: 0, end: 1 },
      { path: "a\rb.ssr", start: 0, end: 1 },
      { path: "a\u001bb.ssr", start: 0, end: 1 },
      { path: "a\u007fb.ssr", start: 0, end: 1 },
    ]) {
      expect(() => makeLoader(badSource)).toThrow(
        new TypeError("provider source location is invalid")
      )
    }
  })

  test("accepts valid source location", () => {
    expect(() =>
      makeLoader({ path: "src/main.ssr", start: 0, end: 10 })
    ).not.toThrow()
  })

  test("snapshots source location so post-construction mutation cannot corrupt defects", async () => {
    const source = { path: "src/main.ssr", start: 2, end: 8 }
    const loader = new ProviderPackageLoader("bun-process", [
      {
        provider: "test/pkg-source-snapshot",
        service: "test/service::Service",
        target: "bun-process",
        module: "test:pkg-source-snapshot",
        exportName: "default",
        loadMode: "eager",
        source,
        importModule: async () => {
          throw new Error("load failed")
        },
      },
    ])
    source.path = ""
    source.start = -1
    source.end = -5
    try {
      await loader.start()
      throw new Error("expected ProviderPackageDefect")
    } catch (error) {
      expect(error).toBeInstanceOf(ProviderPackageDefect)
      const defect = error as ProviderPackageDefect
      expect(defect.frames[0]).toEqual({
        kind: "seseragi",
        path: "src/main.ssr",
        start: 2,
        end: 8,
      })
    }
  })

  test("preserves seseragi source frame on shutdown ProviderPackageDefect", async () => {
    const source = { path: "src/shutdown.ssr", start: 4, end: 12 }
    const entry = defineProviderPackage({
      abi: providerRuntimeAbi,
      provider: "test/pkg-source-shutdown",
      service: "test/service::Service",
      targets: ["bun-process"],
      operations: {},
      shutdown: async () => {
        throw new Error("shutdown failed")
      },
    })
    const loader = new ProviderPackageLoader("bun-process", [
      {
        provider: "test/pkg-source-shutdown",
        service: "test/service::Service",
        target: "bun-process",
        module: "test:pkg-source-shutdown",
        exportName: "default",
        loadMode: "eager",
        source,
        importModule: async () => ({ default: entry }),
      },
    ])
    await loader.start()
    try {
      await loader.shutdown()
      throw new Error("expected ProviderPackageDefect")
    } catch (error) {
      expect(error).toBeInstanceOf(ProviderPackageDefect)
      const defect = error as ProviderPackageDefect
      expect(defect.stage).toBe("shutdown")
      expect(defect.frames[0]).toEqual({
        kind: "seseragi",
        path: "src/shutdown.ssr",
        start: 4,
        end: 12,
      })
    }
  })
})
