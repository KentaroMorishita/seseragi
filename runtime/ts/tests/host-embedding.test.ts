import { describe, expect, test } from "bun:test"
import { die, fail, registerResourceFinalizer, succeed } from "../src/effect"
import {
  createHostRuntime,
  type HostExport,
  HostInvokeError,
  type HostServiceField,
} from "../src/host-embedding"
import {
  invokeProviderOperation,
  ProviderCodecRegistry,
  providerRuntimeAbi,
} from "../src/provider"
import {
  defineProviderFactory,
  defineProviderPackage,
  type ProviderModuleSelection,
  ProviderPackageDefect,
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

const label = (
  provider: ProviderModuleSelection,
  field = "label"
): HostServiceField => ({
  field,
  provider,
  binding: { methods: [] },
  open: (loaded) => ({ service: loaded?.entry }),
})

const any = { kind: "parameter" } as const

const exported = (
  call: HostExport["call"],
  parameters: HostExport["parameters"] = []
): HostExport => ({ parameters, failure: any, success: any, call })

describe("Host Embedding runtime API (#1558)", () => {
  test("rejects unsupported target and unknown binding before running effects", async () => {
    await expect(
      createHostRuntime({
        target: "browser",
        services: [],
        exports: {},
      })
    ).rejects.toThrow("unsupported host embedding target")

    await expect(
      createHostRuntime({
        target: "node-process",
        services: [],
        exports: {},
        bindings: { unknown: {} },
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
      read: exported(() => (env: Record<string, unknown>) => {
        const provider = env.label as { get: () => string }
        return provider.get()
      }),
    }
    const runtimeA = await createHostRuntime({
      target: "node-process",
      services: [label(selection)],
      bindings: { label: { label: "A" } },
      exports,
    })
    const runtimeB = await createHostRuntime({
      target: "node-process",
      services: [label(selection)],
      bindings: { label: { label: "B" } },
      exports,
    })
    expect(await runtimeA.invoke("read", [])).toEqual({
      kind: "success",
      value: "A",
    })
    expect(await runtimeB.invoke("read", [])).toEqual({
      kind: "success",
      value: "B",
    })
    await runtimeA.close()
    expect(closed).toEqual(["A"])
    await expect(runtimeA.invoke("read", [])).rejects.toMatchObject({
      code: "closed",
    })
    expect(await runtimeB.invoke("read", [])).toEqual({
      kind: "success",
      value: "B",
    })
    await runtimeB.close()
    expect(closed).toEqual(["A", "B"])
  })

  test("classifies success, typed failure, defect, and cancellation distinctly", async () => {
    const runtime = await createHostRuntime({
      target: "bun-process",
      services: [],
      exports: {
        ok: exported((value) => succeed(value), [any]),
        err: exported((error) => fail(error), [any]),
        boom: exported(() => die("exploded")),
        wait: exported(() => () => new Promise(() => {})),
      },
    })
    await expect(runtime.invoke("ok", [42])).resolves.toEqual({
      kind: "success",
      value: 42,
    })
    expect(await runtime.invoke("err", ["bad"])).toEqual({
      kind: "failure",
      error: "bad",
    })
    const defectResult = await runtime.invoke("boom", [])
    expect(defectResult.kind).toBe("defect")

    const controller = new AbortController()
    const pending = runtime.invoke("wait", [], {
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
      read: exported(() => (env: Record<string, unknown>) => {
        const provider = env.label as { get: () => string }
        return provider.get()
      }),
    }
    const runtimeA = await createHostRuntime({
      target: "node-process",
      services: [{ ...label(selection), binding: undefined }],
      exports,
    })
    await expect(
      createHostRuntime({
        target: "node-process",
        services: [{ ...label(selection), binding: undefined }],
        exports,
      })
    ).rejects.toThrow("provider singleton is already owned")
    expect(await runtimeA.invoke("read", [])).toEqual({
      kind: "success",
      value: "v1",
    })
    await runtimeA.close()

    const runtimeB = await createHostRuntime({
      target: "node-process",
      services: [{ ...label(selection), binding: undefined }],
      exports,
    })
    expect(await runtimeB.invoke("read", [])).toEqual({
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
        services: [label(selection)],
        bindings: { label: { label: "ignored" } },
        exports: {},
      })
    ).rejects.toThrow("host binding is not accepted: label")
  })

  test("rejects bindings for a field that does not accept them", async () => {
    const created: Array<unknown> = []
    const mod = makeLabelModule([])
    const selection = {
      provider: "acme/label#label",
      service: "acme/label::Label",
      target: "node-process" as const,
      module: "acme/label",
      exportName: "provider",
      factoryExportName: "createProvider",
      loadMode: "eager" as const,
      importModule: async () => {
        created.push(mod)
        return mod
      },
    }
    const refused = createHostRuntime({
      target: "node-process",
      services: [{ ...label(selection), binding: undefined }],
      bindings: { label: { label: "secret" } },
      exports: {},
    })
    await expect(refused).rejects.toThrow("host binding is not accepted: label")
    expect(created).toEqual([])
  })

  test("refuses a missing or wrong binding before the provider loads", async () => {
    let loads = 0
    let calls = 0
    const selection = {
      provider: "acme/label#label",
      service: "acme/label::Label",
      target: "node-process" as const,
      module: "acme/label",
      exportName: "provider",
      factoryExportName: "createProvider",
      loadMode: "eager" as const,
      importModule: async () => {
        loads += 1
        return makeLabelModule([])
      },
    }
    const create = (bindings?: Record<string, unknown>) =>
      createHostRuntime({
        target: "node-process",
        services: [
          { ...label(selection), binding: { methods: ["prepare", "batch"] } },
        ],
        exports: {},
        ...(bindings === undefined ? {} : { bindings }),
      })
    await expect(create()).rejects.toThrow("host binding is missing: label")
    const prepare = () => {
      calls += 1
    }
    const unreadable = {
      prepare,
      get batch() {
        throw new Error("secret")
      },
    }
    for (const value of [null, "secret", { prepare }, unreadable]) {
      const error = await create({ label: value }).catch((cause) => cause)
      expect(error.message).toBe("host binding has the wrong type: label")
    }
    expect(loads).toBe(0)
    const runtime = await create({ label: { prepare, batch: prepare } })
    await runtime.close()
    expect([loads, calls]).toEqual([1, 0])
  })

  test("gives each field its own instance of one provider", async () => {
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
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [label(selection, "first"), label(selection, "second")],
      bindings: { first: { label: "1" }, second: { label: "2" } },
      exports: {
        read: exported(
          () => (env: Record<string, unknown>) =>
            ["first", "second"].map((field) =>
              (env[field] as { get: () => string }).get()
            )
        ),
      },
    })
    expect(await runtime.invoke("read", [])).toEqual({
      kind: "success",
      value: ["1", "2"],
    })
    await runtime.close()
    expect(closed).toEqual(["2", "1"])
  })

  test("rejects a field that is written twice", async () => {
    const service = { field: "a", open: () => ({ service: 1 }) }
    await expect(
      createHostRuntime({
        target: "node-process",
        services: [service, service],
        exports: {},
      })
    ).rejects.toThrow("duplicate host service field: a")
  })

  test("closes what create made, newest first, when a later field fails", async () => {
    const closed: Array<string> = []
    const open = (field: string): HostServiceField => ({
      field,
      open: () => ({
        service: field,
        close: () => {
          closed.push(field)
          throw new Error(`close ${field}`)
        },
      }),
    })
    await expect(
      createHostRuntime({
        target: "node-process",
        services: [
          open("a"),
          open("b"),
          {
            field: "c",
            open: () => {
              throw new Error("open c")
            },
          },
          open("d"),
        ],
        exports: {},
      })
    ).rejects.toThrow("open c")
    expect(closed).toEqual(["b", "a"])
  })

  test("reports the first failure of close with the others as notes", async () => {
    const failing = (field: string): HostServiceField => ({
      field,
      open: () => ({
        service: field,
        close: async () => {
          throw new Error(`close ${field}`)
        },
      }),
    })
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [failing("a"), failing("b"), failing("c")],
      exports: {},
    })
    const error = await runtime.close().catch((cause: unknown) => cause)
    expect(error).toBeInstanceOf(ProviderPackageDefect)
    const defect = error as ProviderPackageDefect
    expect(defect.message).toBe("close c")
    expect(defect.notes.map((note) => note.message)).toEqual([
      "close b",
      "close a",
    ])
  })

  test("keeps the outcome that settled before the cancellation", async () => {
    const outcome = async (turns: number) => {
      const controller = new AbortController()
      const log: Array<string> = []
      const runtime = await createHostRuntime({
        target: "node-process",
        services: [],
        exports: {
          boom: exported(() => () => Promise.reject(new Error("exploded"))),
        },
      })
      const invoked = runtime.invoke("boom", [], {
        signal: controller.signal,
      })
      for (let turn = 0; turn < turns; turn += 1) await Promise.resolve()
      controller.abort()
      log.push((await invoked).kind)
      await runtime.close()
      return log[0]
    }
    const kinds: Array<string | undefined> = []
    for (let turns = 0; turns < 12; turns += 1) kinds.push(await outcome(turns))
    // The rejection settles before the first turn ends.
    expect(kinds.slice(1)).toEqual(Array(11).fill("defect"))
  })

  test("reports a cancellation that comes before a throw", async () => {
    const controller = new AbortController()
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [],
      exports: {
        boom: exported(() => () => {
          controller.abort()
          throw new Error("exploded")
        }),
      },
    })
    expect(
      await runtime.invoke("boom", [], { signal: controller.signal })
    ).toEqual({ kind: "cancelled" })
    await runtime.close()
  })

  test("checks that the runtime is open before the function name", async () => {
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [],
      exports: {},
    })
    const unknown = await runtime
      .invoke("missing", [])
      .catch((cause: unknown) => cause)
    expect(unknown).toBeInstanceOf(HostInvokeError)
    expect(unknown).toMatchObject({ code: "unknown-function" })
    await runtime.close()
    await expect(runtime.invoke("missing", [])).rejects.toMatchObject({
      code: "closed",
    })
  })

  test("checks the input before the function runs", async () => {
    let calls = 0
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [],
      exports: {
        add: {
          parameters: [{ kind: "int" }, { kind: "int" }],
          failure: { kind: "never" },
          success: { kind: "int" },
          call: (left: number, right: number) => {
            calls += 1
            return succeed(left + right)
          },
        },
      },
    })
    expect(await runtime.invoke("add", [1, 2])).toEqual({
      kind: "success",
      value: 3,
    })
    const hostile = {
      get 0(): number {
        throw new Error("secret")
      },
      length: 2,
    }
    const cancelled = AbortSignal.abort()
    for (const input of [[1], [1, 2, 3], [1, "x"], undefined, hostile]) {
      await expect(
        runtime.invoke("add", input, { signal: cancelled })
      ).rejects.toMatchObject({ code: "invalid-input" })
    }
    await expect(runtime.invoke("add", [1, "x"])).rejects.toThrow(
      "input[1] must be a safe integer"
    )
    expect(calls).toBe(1)
    // The result is not a safe integer: a defect, since the function ran.
    const outcome = await runtime.invoke("add", [Number.MAX_SAFE_INTEGER, 1])
    expect(outcome.kind).toBe("defect")
    await runtime.close()
  })

  test("keeps a cancellation that comes before the function throws", async () => {
    const controller = new AbortController()
    let calls = 0
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [],
      exports: {
        boom: exported(() => {
          calls += 1
          controller.abort()
          throw new Error("exploded")
        }),
      },
    })
    const signal = controller.signal
    expect(await runtime.invoke("boom", [], { signal })).toEqual({
      kind: "cancelled",
    })
    expect(await runtime.invoke("boom", [], { signal })).toEqual({
      kind: "cancelled",
    })
    expect(calls).toBe(1)
    await runtime.close()
  })

  test("closes a service after the cleanup of a cancelled call", async () => {
    const log: Array<string> = []
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [
        {
          field: "a",
          open: () => ({
            service: 1,
            close: () => {
              log.push("service closed")
            },
          }),
        },
      ],
      exports: {
        wait: exported(() => (_env, context) => {
          context.onCancel(async () => {
            await Bun.sleep(20)
            log.push("cleanup done")
          })
          return new Promise(() => {})
        }),
      },
    })
    const pending = runtime.invoke("wait", [])
    await runtime.close()
    expect(await pending).toEqual({ kind: "cancelled" })
    expect(log).toEqual(["cleanup done", "service closed"])
  })

  test("shuts a provider down after its operations complete", async () => {
    const log: Array<string> = []
    const base = {
      abi: providerRuntimeAbi,
      provider: "acme/slow#slow",
      service: "acme/slow::Slow",
      targets: ["node-process"],
    } as const
    const unit = { kind: "unit" } as const
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [
        {
          field: "slow",
          provider: {
            provider: base.provider,
            service: base.service,
            target: "node-process",
            module: "acme/slow",
            exportName: "provider",
            loadMode: "eager",
            importModule: async () => ({
              provider: defineProviderPackage({
                ...base,
                operations: {
                  work: async () => {
                    await Bun.sleep(20)
                    log.push("operation done")
                    return { kind: "success", value: undefined }
                  },
                },
                shutdown: async () => {
                  log.push("shutdown")
                },
              }),
            }),
          },
          open: (loaded) => ({ service: loaded?.entry }),
        },
      ],
      exports: {
        work: exported(() => async (env, context) => {
          await invokeProviderOperation({
            provider: base.provider,
            service: base.service,
            entry: env.slow as never,
            operation: {
              identity: "acme/slow::Slow#work",
              kind: "one-shot",
              input: unit,
              success: unit,
              failure: { kind: "never" },
            },
            input: undefined,
            codecs: new ProviderCodecRegistry([]),
            context,
          })
        }),
      },
    })
    const pending = runtime.invoke("work", [])
    await Promise.resolve()
    await runtime.close()
    expect(await pending).toEqual({ kind: "cancelled" })
    expect(log).toEqual(["operation done", "shutdown"])
  })

  test("reports a failed finalizer as a defect that keeps the outcome", async () => {
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [],
      exports: {
        ok: exported(() => (_env, context) => {
          registerResourceFinalizer(context, () => {
            throw new Error("release")
          })
          return 1
        }),
        bad: exported(() => (_env, context) => {
          registerResourceFinalizer(context, () => {
            throw new Error("release")
          })
          throw new Error("use")
        }),
      },
    })
    const ok = await runtime.invoke("ok", [])
    expect(ok).toMatchObject({
      kind: "defect",
      defect: {
        message: "release",
        suppressed: [{ kind: "success", value: 1 }],
      },
    })
    const bad = await runtime.invoke("bad", [])
    expect(bad).toMatchObject({
      kind: "defect",
      defect: { message: "use", suppressed: [{ message: "release" }] },
    })
    await runtime.close()
  })

  test("rejects unsupported targets and exports without a call function", async () => {
    for (const target of ["browser", "deno", ""]) {
      await expect(
        createHostRuntime({
          target: target as never,
          services: [],
          exports: {},
        })
      ).rejects.toThrow("unsupported host embedding target")
    }
    const workersRuntime = await createHostRuntime({
      target: "workers",
      services: [],
      exports: {},
    })
    await workersRuntime.close()
    for (const badExport of [null, {}, { call: "nope" }]) {
      await expect(
        createHostRuntime({
          target: "node-process",
          services: [],
          exports: { bad: badExport as never },
        })
      ).rejects.toThrow("invalid host export")
    }
  })

  test("snapshots service.provider.source so later mutation cannot corrupt close defects", async () => {
    const source = { path: "app/host.ssr", start: 3, end: 9 }
    const runtime = await createHostRuntime({
      target: "node-process",
      services: [
        {
          field: "failing",
          provider: {
            provider: "acme/failing#f",
            service: "acme/failing::Failing",
            target: "node-process",
            module: "acme/failing",
            exportName: "provider",
            loadMode: "eager",
            source,
            importModule: async () => ({
              provider: defineProviderPackage({
                abi: providerRuntimeAbi,
                provider: "acme/failing#f",
                service: "acme/failing::Failing",
                targets: ["node-process"],
                operations: {},
              }),
            }),
          },
          open: () => ({
            service: {},
            close: () => {
              throw new Error("close boom")
            },
          }),
        },
      ],
      exports: {},
    })
    source.path = ""
    source.start = -1
    source.end = -2
    try {
      await runtime.close()
      throw new Error("expected ProviderPackageDefect")
    } catch (error) {
      expect(error).toBeInstanceOf(ProviderPackageDefect)
      const defect = error as ProviderPackageDefect
      expect(defect.frames[0]).toEqual({
        kind: "seseragi",
        path: "app/host.ssr",
        start: 3,
        end: 9,
      })
    }
  })
})
