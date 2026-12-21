import { describe, expect, test } from "bun:test"
import { die, fail, succeed } from "../src/effect"
import {
  createHostRuntime,
  HostRuntimeClosedError,
} from "../src/host-embedding"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderFactory,
  defineProviderPackage,
} from "../src/provider-package"

const makeLabelModule = (closed: Array<string>) => ({
  provider: defineProviderPackage({
    abi: providerRuntimeAbi,
    provider: "acme/label#label",
    service: "acme/label::Label",
    targets: ["node-process", "bun-process"],
    operations: { get: () => "v1" },
  }),
  createProvider: defineProviderFactory<{ label: string }>({
    abi: providerRuntimeAbi,
    provider: "acme/label#label",
    service: "acme/label::Label",
    targets: ["node-process", "bun-process"],
    create: ({ label }) =>
      defineProviderPackage({
        abi: providerRuntimeAbi,
        provider: "acme/label#label",
        service: "acme/label::Label",
        targets: ["node-process", "bun-process"],
        operations: { get: () => label },
        shutdown: async () => {
          closed.push(label)
        },
      }),
  }),
})

describe("Host Embedding runtime API (#1558)", () => {
  test("rejects unsupported target and unknown binding before running effects", async () => {
    await expect(
      createHostRuntime({
        target: "browser",
        providers: [],
        exports: {},
      })
    ).rejects.toThrow("unsupported host embedding target")

    await expect(
      createHostRuntime({
        target: "node-process",
        providers: [],
        exports: {},
        bindings: { "acme/unknown#x": {} },
      })
    ).rejects.toThrow("unknown host binding")
  })

  test("isolates two concurrent runtimes and independent close()", async () => {
    const closed: Array<string> = []
    const mod = makeLabelModule(closed)
    const selection = {
      provider: "acme/label#label",
      service: "acme/label::Label",
      target: "node-process" as const,
      module: "acme/label",
      exportName: "provider",
      factoryExportName: "createProvider",
      loadMode: "eager" as const,
      importModule: async () => mod,
    }
    const exports = {
      read: () => (env: Record<string, unknown>) => {
        const provider = env["acme/label#label"] as { get: () => string }
        return provider.get()
      },
    }
    const runtimeA = await createHostRuntime({
      target: "node-process",
      providers: [selection],
      bindings: { "acme/label#label": { label: "A" } },
      exports,
    })
    const runtimeB = await createHostRuntime({
      target: "node-process",
      providers: [selection],
      bindings: { "acme/label#label": { label: "B" } },
      exports,
    })
    expect(await runtimeA.invoke("read", undefined)).toEqual({
      kind: "success",
      value: "A",
    })
    expect(await runtimeB.invoke("read", undefined)).toEqual({
      kind: "success",
      value: "B",
    })
    await runtimeA.close()
    expect(closed).toEqual(["A"])
    await expect(runtimeA.invoke("read", undefined)).rejects.toBeInstanceOf(
      HostRuntimeClosedError
    )
    expect(await runtimeB.invoke("read", undefined)).toEqual({
      kind: "success",
      value: "B",
    })
    await runtimeB.close()
    expect(closed).toEqual(["A", "B"])
  })

  test("classifies success, typed failure, defect, and cancellation distinctly", async () => {
    const runtime = await createHostRuntime({
      target: "bun-process",
      providers: [],
      exports: {
        ok: (value) => succeed(value),
        err: (error) => fail(error),
        boom: () => die("exploded"),
        wait: () => () => new Promise(() => {}),
      },
    })
    await expect(runtime.invoke("ok", 42)).resolves.toEqual({
      kind: "success",
      value: 42,
    })
    expect(await runtime.invoke("err", "bad")).toEqual({
      kind: "failure",
      error: "bad",
    })
    const defectResult = await runtime.invoke("boom", undefined)
    expect(defectResult.kind).toBe("defect")

    const controller = new AbortController()
    const pending = runtime.invoke("wait", undefined, {
      signal: controller.signal,
    })
    controller.abort()
    expect(await pending).toEqual({ kind: "cancelled" })
    await runtime.close()
  })

  test("keeps v1 singleton ownership and allows recreate after close", async () => {
    const closed: Array<string> = []
    const mod = makeLabelModule(closed)
    const selection = {
      provider: "acme/label#label",
      service: "acme/label::Label",
      target: "node-process" as const,
      module: "acme/label",
      exportName: "provider",
      loadMode: "eager" as const,
      importModule: async () => mod,
    }
    const exports = {
      read: () => (env: Record<string, unknown>) => {
        const provider = env["acme/label#label"] as { get: () => string }
        return provider.get()
      },
    }
    const runtimeA = await createHostRuntime({
      target: "node-process",
      providers: [selection],
      exports,
    })
    await expect(
      createHostRuntime({
        target: "node-process",
        providers: [selection],
        exports,
      })
    ).rejects.toThrow("provider singleton is already owned")
    expect(await runtimeA.invoke("read", undefined)).toEqual({
      kind: "success",
      value: "v1",
    })
    await runtimeA.close()

    const runtimeB = await createHostRuntime({
      target: "node-process",
      providers: [selection],
      exports,
    })
    expect(await runtimeB.invoke("read", undefined)).toEqual({
      kind: "success",
      value: "v1",
    })
    await runtimeB.close()
  })

  test("rejects bindings for v1 provider without factoryExportName", async () => {
    const mod = makeLabelModule([])
    const selection = {
      provider: "acme/label#label",
      service: "acme/label::Label",
      target: "node-process" as const,
      module: "acme/label",
      exportName: "provider",
      loadMode: "eager" as const,
      importModule: async () => mod,
    }
    await expect(
      createHostRuntime({
        target: "node-process",
        providers: [selection],
        bindings: { "acme/label#label": { label: "ignored" } },
        exports: {},
      })
    ).rejects.toThrow("provider bindings require factoryExportName")
  })
})
