import { describe, expect, test } from "bun:test"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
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
})
