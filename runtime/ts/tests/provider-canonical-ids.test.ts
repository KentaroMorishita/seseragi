import { describe, expect, test } from "bun:test"
import { adoptProviderHandle, providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"

describe("provider canonical identifier validation (#1971)", () => {
  test("adoptProviderHandle rejects empty, whitespace, and control-character handle types", () => {
    const owner = { provider: "acme/p#a", service: "acme/s::S" }
    for (const handleType of ["", "   ", " Handle", "Handle ", "Hand\nle"]) {
      expect(() => adoptProviderHandle({}, owner, handleType)).toThrow(
        TypeError
      )
    }
    expect(adoptProviderHandle({}, owner, "acme/s::Handle")).toBeDefined()
  })

  test("defineProviderPackage rejects whitespace and control characters in identities", () => {
    for (const bad of ["acme/p a", "acme/p\na", " acme/p#a", "acme/p#a "]) {
      expect(() =>
        defineProviderPackage({
          abi: providerRuntimeAbi,
          provider: bad,
          service: "acme/s::S",
          targets: ["node-process"],
          operations: {},
        })
      ).toThrow(TypeError)
      expect(() =>
        defineProviderPackage({
          abi: providerRuntimeAbi,
          provider: "acme/p#a",
          service: bad,
          targets: ["node-process"],
          operations: {},
        })
      ).toThrow(TypeError)
    }
  })

  test("ProviderPackageLoader rejects whitespace and control characters in module and exportName", () => {
    for (const bad of ["", "   ", " mod", "mod ", "mod\nx"]) {
      expect(
        () =>
          new ProviderPackageLoader("node-process", [
            {
              provider: "acme/p#a",
              service: "acme/s::S",
              target: "node-process",
              module: bad,
              exportName: "provider",
              loadMode: "eager",
              importModule: async () => ({}),
            },
          ])
      ).toThrow(TypeError)
      expect(
        () =>
          new ProviderPackageLoader("node-process", [
            {
              provider: "acme/p#a",
              service: "acme/s::S",
              target: "node-process",
              module: "acme/mod",
              exportName: bad,
              loadMode: "eager",
              importModule: async () => ({}),
            },
          ])
      ).toThrow(TypeError)
      expect(
        () =>
          new ProviderPackageLoader("node-process", [
            {
              provider: "acme/p#a",
              service: "acme/s::S",
              target: "node-process",
              module: "acme/mod",
              exportName: "provider",
              factoryExportName: bad,
              loadMode: "eager",
              importModule: async () => ({}),
            },
          ])
      ).toThrow(TypeError)
    }
  })
})
