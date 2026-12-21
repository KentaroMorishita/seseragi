import { describe, expect, test } from "bun:test"
import { providerRuntimeAbi } from "../src/provider"
import {
  createProviderRuntimeOwner,
  defineProviderFactory,
  defineProviderPackage,
  ProviderPackageDefect,
  ProviderPackageLoader,
} from "../src/provider-package"

const makeCounterModule = (closed: Array<string>) => {
  const createEntry = (label: string) =>
    defineProviderPackage({
      abi: providerRuntimeAbi,
      provider: "acme/counter#counter",
      service: "acme/counter::Counter",
      targets: ["node-process", "bun-process"],
      operations: {
        label: () => label,
      },
      shutdown: async () => {
        closed.push(label)
      },
    })
  return {
    provider: createEntry("v1-singleton"),
    createProvider: defineProviderFactory<{ label: string }>({
      abi: providerRuntimeAbi,
      provider: "acme/counter#counter",
      service: "acme/counter::Counter",
      targets: ["node-process", "bun-process"],
      create: ({ label }) => createEntry(label),
    }),
  }
}

describe("ProviderPackageLoader runtime ownership and factory export (#1558)", () => {
  test("two concurrent runtimes using a factory get isolated instances and shutdowns", async () => {
    const closed: Array<string> = []
    const mod = makeCounterModule(closed)
    const loaderA = new ProviderPackageLoader(
      "node-process",
      [
        {
          provider: "acme/counter#counter",
          service: "acme/counter::Counter",
          target: "node-process",
          module: "acme/counter",
          exportName: "provider",
          factoryExportName: "createProvider",
          bindings: { label: "runtime-a" },
          loadMode: "eager",
          importModule: async () => mod,
        },
      ],
      createProviderRuntimeOwner()
    )
    const loaderB = new ProviderPackageLoader(
      "node-process",
      [
        {
          provider: "acme/counter#counter",
          service: "acme/counter::Counter",
          target: "node-process",
          module: "acme/counter",
          exportName: "provider",
          factoryExportName: "createProvider",
          bindings: { label: "runtime-b" },
          loadMode: "eager",
          importModule: async () => mod,
        },
      ],
      createProviderRuntimeOwner()
    )
    await loaderA.start()
    await loaderB.start()
    const a = await loaderA.load("acme/counter#counter")
    const b = await loaderB.load("acme/counter#counter")
    expect((a.entry.label as () => string)()).toBe("runtime-a")
    expect((b.entry.label as () => string)()).toBe("runtime-b")
    await loaderA.shutdown()
    expect(closed).toEqual(["runtime-a"])
    expect((b.entry.label as () => string)()).toBe("runtime-b")
    await loaderB.shutdown()
    expect(closed).toEqual(["runtime-a", "runtime-b"])
  })

  test("pointing factoryExportName at a v1 entry fails without reinterpreting it", async () => {
    const mod = makeCounterModule([])
    const loader = new ProviderPackageLoader("node-process", [
      {
        provider: "acme/counter#counter",
        service: "acme/counter::Counter",
        target: "node-process",
        module: "acme/counter",
        exportName: "provider",
        factoryExportName: "provider",
        loadMode: "eager",
        importModule: async () => mod,
      },
    ])
    await expect(loader.start()).rejects.toBeInstanceOf(ProviderPackageDefect)
  })

  test("legacy v1 entry without explicit owner keeps singleton rejection", async () => {
    const mod = makeCounterModule([])
    const selection = {
      provider: "acme/counter#counter",
      service: "acme/counter::Counter",
      target: "node-process" as const,
      module: "acme/counter",
      exportName: "provider",
      loadMode: "eager" as const,
      importModule: async () => mod,
    }
    const loaderA = new ProviderPackageLoader("node-process", [selection])
    const loaderB = new ProviderPackageLoader("node-process", [selection])
    await loaderA.start()
    await expect(loaderB.start()).rejects.toBeInstanceOf(ProviderPackageDefect)
    await loaderA.shutdown()
    // After shutdown releases ownership, a new loader can acquire it.
    const loaderC = new ProviderPackageLoader("node-process", [selection])
    await loaderC.start()
    await loaderC.shutdown()
  })

  test("rejects bindings on v1 entry without factoryExportName in loader", () => {
    const mod = makeCounterModule([])
    expect(
      () =>
        new ProviderPackageLoader("node-process", [
          {
            provider: "acme/counter#counter",
            service: "acme/counter::Counter",
            target: "node-process",
            module: "acme/counter",
            exportName: "provider",
            bindings: { label: "ignored" },
            loadMode: "eager",
            importModule: async () => mod,
          },
        ])
    ).toThrow("provider bindings require factoryExportName")
  })

  test("v1 entry still uses global singleton state even with explicit owner", async () => {
    const mod = makeCounterModule([])
    const selection = {
      provider: "acme/counter#counter",
      service: "acme/counter::Counter",
      target: "node-process" as const,
      module: "acme/counter",
      exportName: "provider",
      loadMode: "eager" as const,
      importModule: async () => mod,
    }
    const loaderA = new ProviderPackageLoader(
      "node-process",
      [selection],
      createProviderRuntimeOwner()
    )
    const loaderB = new ProviderPackageLoader(
      "node-process",
      [selection],
      createProviderRuntimeOwner()
    )
    await loaderA.start()
    await expect(loaderB.start()).rejects.toBeInstanceOf(ProviderPackageDefect)
    await loaderA.shutdown()
    const loaderC = new ProviderPackageLoader(
      "node-process",
      [selection],
      createProviderRuntimeOwner()
    )
    await loaderC.start()
    await loaderC.shutdown()
  })
})
