import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import {
  type Decimal,
  format as formatDecimal,
  parse as parseDecimal,
} from "../src/decimal"
import { createEffectExecution, isEffectCancellation, run } from "../src/effect"
import {
  annotateForeignTask,
  createForeignTaskModule,
  type ForeignCodec,
  invokeForeignPure,
  invokeForeignRegistration,
  invokeForeignTask,
  nullableToMaybe,
  releaseForeignRegistration,
  renderCancellationDiagnostic,
  renderJsErrorDiagnostic,
  renderRuntimeDefectDiagnostic,
  renderTypedFailureDiagnostic,
} from "../src/foreign"

describe("foreign TypeScript boundary", () => {
  test("copies readonly collections and Bytes in both directions", () => {
    const hostArray = [1, 2]
    const hostBytes = new Uint8Array([3, 4])
    const namespace = {
      snapshot: (values: number[], bytes: Uint8Array) => {
        values.push(99)
        bytes[0] = 99
        return { values, bytes }
      },
    }
    const sourceArray = [1, 2]
    const sourceBytes = new Uint8Array([3, 4])
    const result = invokeForeignPure(
      namespace,
      "snapshot",
      "function",
      [sourceArray, sourceBytes],
      [{ array: "int" }, "bytes"],
      { record: { values: { array: "int" }, bytes: "bytes" } }
    ) as { values: number[]; bytes: Uint8Array }

    expect(sourceArray).toEqual(hostArray)
    expect(sourceBytes).toEqual(hostBytes)
    expect(result.values).toEqual([1, 2, 99])
    expect(result.bytes).toEqual(new Uint8Array([99, 4]))
    namespace.snapshot([], new Uint8Array())
    expect(result.values).toEqual([1, 2, 99])
  })

  test("checks the holes of a sparse host array as undefined", () => {
    // biome-ignore lint/suspicious/noSparseArray: the hole is under test.
    const namespace = { sparse: () => [1, , 2] }
    const call = (result: Parameters<typeof invokeForeignPure>[5]) =>
      invokeForeignPure(namespace, "sparse", "function", [], [], result)

    expect(() => call({ array: "int" })).toThrow("sparse[1] must be")
    expect(() => call({ mutableArray: "int" })).toThrow("sparse[1] must be")
    expect(call({ array: { undefinedOr: "int" } })).toEqual([1, undefined, 2])
  })

  test("describes every value that a host task throws", async () => {
    for (const [thrown, message] of [
      [new TypeError("typed"), "typed"],
      [{ message: "plain object" }, "plain object"],
      ["text", "text"],
      [Object.create(null), "the host threw a value that has no text"],
    ] as const) {
      const namespace = {
        fail: () => {
          throw thrown
        },
      }
      const result = await run(
        invokeForeignTask(
          createForeignTaskModule(async () => namespace),
          "fail",
          "function",
          [],
          [],
          "int"
        ),
        {}
      )
      expect(result).toMatchObject({ kind: "failure", error: { message } })
    }
  })

  test("adapts a curried synchronous callback to one host call", () => {
    const result = invokeForeignPure(
      {
        call: (callback: (left: string, right: string) => string) =>
          callback("a", "b"),
      },
      "call",
      "function",
      [(left: string) => (right: string) => `${left}:${right}`],
      [
        {
          callback: {
            parameters: ["string", "string"],
            result: "string",
          },
        },
      ],
      "string"
    )
    expect(result).toBe("a:b")
  })

  test("turns null and undefined into Nothing and other values into Just", () => {
    expect(nullableToMaybe(null)).toEqual({ tag: "Nothing" })
    expect(nullableToMaybe(undefined)).toEqual({ tag: "Nothing" })
    expect(nullableToMaybe("value")).toEqual({ tag: "Just", value: "value" })
    expect(nullableToMaybe(0)).toEqual({ tag: "Just", value: 0 })
  })

  test("drops callback arguments beyond the declared ones", () => {
    const codecs = [
      { callback: { parameters: ["string"], result: "string" } },
      { array: "string" },
    ] as const
    const result = invokeForeignPure(
      {
        mapValues: (
          callback: (value: string) => string,
          values: ReadonlyArray<string>
        ) => values.map(callback),
      },
      "mapValues",
      "function",
      [(value: string) => `${value}!`, ["a", "b"]],
      codecs,
      { array: "string" }
    )
    expect(result).toEqual(["a!", "b!"])
  })

  test("reports a callback called with too few arguments as the cause", () => {
    let error: unknown
    try {
      invokeForeignPure(
        {
          call: (callback: (left: string, right?: string) => string) =>
            callback("a"),
        },
        "call",
        "function",
        [(left: string) => (right: string) => `${left}:${right}`],
        [
          {
            callback: {
              parameters: ["string", "string"],
              result: "string",
            },
          },
        ],
        "string"
      )
    } catch (caught) {
      error = caught
    }
    expect(error).toBeInstanceOf(TypeError)
    expect((error as Error).message).toBe(
      "foreign pure binding call threw: argument 1 was called with 1 argument(s), expected 2"
    )
    expect((error as Error).cause).toBeInstanceOf(TypeError)
  })

  test("constructs opaque handles and invokes methods and properties", () => {
    class Counter {
      constructor(readonly value: number) {}
      add(delta: number): number {
        return this.value + delta
      }
    }
    const counter = invokeForeignPure(
      { Counter },
      "Counter",
      "constructor",
      [40],
      ["int"],
      "opaque"
    )
    expect(
      invokeForeignPure(
        {},
        "add",
        "method",
        [counter, 2],
        ["opaque", "int"],
        "int"
      )
    ).toBe(42)
    expect(
      invokeForeignPure({}, "value", "property", [counter], ["opaque"], "int")
    ).toBe(40)
  })

  test("keeps an opaque host value that is not an object", () => {
    const symbol = Symbol("host")
    for (const value of ["on", "", 0, 1.5, false, 2n, symbol]) {
      const host = {
        value: () => value,
        list: () => [value],
        record: () => ({ value }),
        same: (given: unknown) => given === value,
        through: (callback: (given: unknown) => unknown) =>
          callback(value) === value,
      }
      const read = (name: string, codec: ForeignCodec) =>
        invokeForeignPure(host, name, "function", [], [], codec)
      expect(read("value", "opaque")).toBe(value)
      expect(read("list", { array: "opaque" })).toEqual([value])
      expect(read("record", { record: { value: "opaque" } })).toEqual({ value })
      expect(
        invokeForeignPure(host, "same", "function", [value], ["opaque"], "bool")
      ).toBe(true)
      expect(
        invokeForeignPure(
          host,
          "through",
          "function",
          [(given: unknown) => given],
          [{ callback: { parameters: ["opaque"], result: "opaque" } }],
          "bool"
        )
      ).toBe(true)
      expect(() => read("value", "js-object")).toThrow()
    }
    for (const value of [null, undefined]) {
      const host = { value: () => value }
      expect(() =>
        invokeForeignPure(host, "value", "function", [], [], "opaque")
      ).toThrow()
    }
  })

  test("spreads a rest argument after the other arguments", async () => {
    const host = {
      join: (separator: string, ...parts: string[]) => parts.join(separator),
      count: (...values: number[]) => values.length,
    }
    expect(
      invokeForeignPure(
        host,
        "join",
        "function",
        ["-", ["a", "b", "c"]],
        ["string", { array: "string" }],
        "string",
        true
      )
    ).toBe("a-b-c")
    expect(
      invokeForeignPure(
        host,
        "count",
        "function",
        [[]],
        [{ array: "int" }],
        "int",
        true
      )
    ).toBe(0)
    class Bag {
      readonly items: number[] = []
      push(...items: number[]): number {
        this.items.push(...items)
        return this.items.length
      }
    }
    const bag = new Bag()
    expect(
      invokeForeignPure(
        {},
        "push",
        "method",
        [bag, [1, 2]],
        ["opaque", { array: "int" }],
        "int",
        true
      )
    ).toBe(2)
    const module = createForeignTaskModule(async () => host)
    expect(
      await run(
        invokeForeignTask(
          module,
          "join",
          "function",
          [", ", ["x", "y"]],
          ["string", { array: "string" }],
          "string",
          true
        ),
        {}
      )
    ).toEqual({ kind: "success", value: "x, y" })
  })

  test("reports its own errors as generated interop frames", async () => {
    const readSource = (url: string) =>
      readFileSync(url.replace(/^file:\/\//, ""), "utf8")
    const host = {
      half: () => 1.5,
      throws: () => {
        throw new TypeError("host boom")
      },
      arrow: () => 1,
    }
    const module = createForeignTaskModule(async () => host)
    const thrown = async (
      member: string,
      effect = invokeForeignTask(module, member, "function", [], [], "int")
    ) => {
      const exit = await run(effect, {})
      if (exit.kind !== "failure") throw new Error("expected a failure")
      const text = renderJsErrorDiagnostic(exit.error, readSource)
      return JSON.parse(text ?? "null").groups[0]
    }
    const generated = (name: string | null) => ({
      role: "Thrown",
      frames: [
        {
          language: "interop",
          function: name,
          uri: null,
          range: null,
          generated: true,
        },
      ],
    })

    expect(await thrown("missing")).toEqual(generated("missing"))
    expect(await thrown("half")).toEqual(generated("half"))
    expect(await thrown("throws")).toMatchObject({
      frames: [{ language: "typescript", function: "throws" }],
    })

    expect(
      await thrown(
        "arrow",
        invokeForeignTask(module, "arrow", "constructor", [], [], "int")
      )
    ).toEqual(generated("arrow"))
    expect(
      await thrown(
        "half",
        invokeForeignRegistration(module, "half", "function", [], [], {
          kind: "disposer",
        })
      )
    ).toEqual(generated("half"))
    expect(
      await thrown("stop", releaseForeignRegistration({}, "stop"))
    ).toEqual(generated("stop"))

    const pure = (member: string) => {
      try {
        invokeForeignPure(host, member, "function", [], [], "int")
      } catch (error) {
        const text = renderRuntimeDefectDiagnostic(error, readSource)
        return JSON.parse(text).groups[0]
      }
      throw new Error("expected a defect")
    }
    expect(pure("half")).toEqual(generated(null))
    expect(pure("missing")).toEqual(generated(null))
    expect(pure("throws")).toMatchObject({
      frames: [{ language: "typescript", function: "throws" }],
    })
  })

  test("reports every host call from the outermost to the one that threw", async () => {
    // Bun drops the frame of a call in the tail position, so no call is there.
    const inner = (): number => {
      throw new Error("inner")
    }
    async function later() {
      await null
      const value = inner()
      return value + 1
    }
    function runInvocation() {
      const value = inner()
      return value + 1
    }
    class Boom {
      constructor() {
        throw new TypeError("constructor")
      }
    }
    const host = {
      outer: () => {
        const value = inner()
        return value + 1
      },
      later,
      Boom,
      parse: () => JSON.parse("{"),
      runInvocation,
      unnamed: (() => () => {
        throw new Error("unnamed")
      })(),
    }
    const readSource = (url: string) =>
      readFileSync(url.replace(/^file:\/\//, ""), "utf8")
    const names = (diagnostic: string | undefined) =>
      JSON.parse(diagnostic ?? "null").groups[0].frames.map(
        (frame: { language: string; function: string | null }) => {
          expect(frame.language).toBe("typescript")
          return frame.function
        }
      )
    const module = createForeignTaskModule(async () => host)
    const task = async (
      member: string,
      kind: "function" | "constructor" = "function"
    ) => {
      const exit = await run(
        invokeForeignTask(module, member, kind, [], [], "int"),
        {}
      )
      if (exit.kind !== "failure") throw new Error("expected a failure")
      return names(renderJsErrorDiagnostic(exit.error, readSource))
    }

    expect(await task("outer")).toEqual(["outer", "inner"])
    expect(await task("later")).toEqual(["later", "inner"])
    expect(await task("Boom", "constructor")).toEqual(["Boom"])
    expect(await task("unnamed")).toEqual([null])
    expect(await task("runInvocation")).toEqual(["runInvocation", "inner"])
    // The tail call of the host leaves no frame of it, nor one of the runtime.
    expect(await task("parse")).toEqual([])
    try {
      invokeForeignPure(host, "outer", "function", [], [], "int")
      throw new Error("expected a defect")
    } catch (error) {
      expect(names(renderRuntimeDefectDiagnostic(error, readSource))).toEqual([
        "outer",
        "inner",
      ])
    }
  })

  test("memoizes task module success and failure and preserves phases", async () => {
    let loads = 0
    const module = createForeignTaskModule(async () => {
      loads += 1
      return {
        sync: () => 1,
        promise: async () => 2,
        throws: () => {
          throw new Error("sync boom")
        },
        rejects: async () => {
          throw new Error("async boom")
        },
      }
    })
    const call = (member: string) =>
      run(invokeForeignTask(module, member, "function", [], [], "int"), {})

    expect(await Promise.all([call("sync"), call("promise")])).toEqual([
      { kind: "success", value: 1 },
      { kind: "success", value: 2 },
    ])
    expect(loads).toBe(1)
    expect(await call("missing")).toMatchObject({
      kind: "failure",
      error: { phase: "BindingLookup" },
    })
    expect(
      await run(
        invokeForeignTask(module, "sync", "function", [1.5], ["int"], "int"),
        {}
      )
    ).toMatchObject({
      kind: "failure",
      error: { phase: "SynchronousThrow" },
    })
    expect(await call("throws")).toMatchObject({
      kind: "failure",
      error: { phase: "SynchronousThrow", message: "sync boom" },
    })
    const rejection = await call("rejects")
    expect(rejection).toMatchObject({
      kind: "failure",
      error: {
        phase: "PromiseRejection",
        message: "async boom",
        hostStack: expect.stringContaining("rejects"),
        observedStack: expect.stringContaining("foreign task rejects observed"),
        adapterFrame: { language: "interop", generated: true },
      },
    })

    let failedLoads = 0
    const failed = createForeignTaskModule(async () => {
      failedLoads += 1
      throw new Error("load boom")
    })
    for (let attempt = 0; attempt < 2; attempt += 1) {
      expect(
        await run(
          invokeForeignTask(failed, "run", "function", [], [], "unit"),
          {}
        )
      ).toMatchObject({
        kind: "failure",
        error: { phase: "ModuleLoad", message: "load boom" },
      })
    }
    expect(failedLoads).toBe(1)
  })

  test("shares one task load across aliases of the exact host identity", async () => {
    let loads = 0
    const load = async () => {
      loads += 1
      return { value: () => 42 }
    }
    const first = createForeignTaskModule(load, "file:///host/value.mjs")
    const alias = createForeignTaskModule(load, "file:///host/value.mjs")

    const results = await Promise.all(
      [first, alias].map((module) =>
        run(invokeForeignTask(module, "value", "function", [], [], "int"), {})
      )
    )

    expect(results).toEqual([
      { kind: "success", value: 42 },
      { kind: "success", value: 42 },
    ])
    expect(loads).toBe(1)
  })

  test("cancels a caller waiting on a host Promise without retrying the load", async () => {
    let resolveHost: ((value: number) => void) | undefined
    const module = createForeignTaskModule(async () => ({
      wait: () =>
        new Promise<number>((resolve) => {
          resolveHost = resolve
        }),
    }))
    const execution = createEffectExecution()
    const pending = run(
      invokeForeignTask(module, "wait", "function", [], [], "int"),
      {},
      execution.context
    )
    const observed = pending.then(
      () => undefined,
      (error: unknown) => error
    )
    while (resolveHost === undefined) await Promise.resolve()
    await execution.cancel()
    expect(isEffectCancellation(await observed)).toBe(true)
    resolveHost(1)
    await execution.close()
  })

  test("validates explicit JS boundary types without weakening unsupported values", () => {
    const object = { value: 1 }
    const mutable = [1, 2]
    const huge = 9007199254740993123456789n
    expect(
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [object],
        ["js-object"],
        "js-object"
      )
    ).toBe(object)
    expect(
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [mutable],
        [{ mutableArray: "int" }],
        { mutableArray: "int" }
      )
    ).toBe(mutable)
    expect(
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [null],
        [{ nullable: "string" }],
        { nullable: "string" }
      )
    ).toBeNull()
    expect(
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [huge],
        ["bigint"],
        "bigint"
      )
    ).toBe(huge)
    expect(() =>
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [Number(huge)],
        ["bigint"],
        "bigint"
      )
    ).toThrow("bigint")
    expect(() =>
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        [{}],
        ["unsupported"],
        "unsupported"
      )
    ).toThrow("unsupported foreign boundary type")
  })

  test("adapts Decimal through canonical strings without JS number coercion", () => {
    const parsed = parseDecimal("12345678901234567890.000000000000000001")
    if (parsed.tag === "Left") throw new Error("Decimal fixture failed")
    let observed: unknown
    const returned = invokeForeignPure<Decimal>(
      {
        same: (value: unknown) => {
          observed = value
          return value
        },
      },
      "same",
      "function",
      [parsed.value],
      ["decimal"],
      "decimal"
    )
    expect(observed).toBe("12345678901234567890.000000000000000001")
    expect(formatDecimal(returned)).toBe(
      "12345678901234567890.000000000000000001"
    )
    expect(() =>
      invokeForeignPure(
        { invalid: () => Number.NaN },
        "invalid",
        "function",
        [],
        [],
        "decimal"
      )
    ).toThrow("Decimal string")
  })

  test("passes every number through a Float in both directions", () => {
    const seen: unknown[] = []
    const namespace = {
      echo(values: readonly number[], callback: (value: number) => number) {
        seen.push(...values)
        return values.map(callback)
      },
    }
    const values = [Number.NaN, Infinity, -Infinity, -0, 1.5]
    const returned = invokeForeignPure(
      namespace,
      "echo",
      "function",
      [values, (value: number) => value],
      [
        { array: "float" },
        { callback: { parameters: ["float"], result: "float" } },
      ],
      { array: "float" }
    )
    expect(seen).toEqual(values)
    expect(returned).toEqual(values)
    expect(() =>
      invokeForeignPure({ f: () => "1" }, "f", "function", [], [], "float")
    ).toThrow("number")
  })

  test("keeps explicit raw callbacks stable across retention and reentrancy", () => {
    let retained: ((value: string) => string) | undefined
    const namespace = {
      retain(callback: (value: string) => string) {
        retained = callback
      },
      invoke(value: string) {
        return retained?.(value)
      },
    }
    const callback = (value: string): string =>
      value === "outer"
        ? `outer:${invokeForeignPure(
            namespace,
            "invoke",
            "function",
            ["inner"],
            ["string"],
            "string"
          )}`
        : value

    invokeForeignPure(
      namespace,
      "retain",
      "function",
      [callback],
      [{ rawCallback: true }],
      "unit"
    )
    expect(retained).toBe(callback)
    expect(
      invokeForeignPure(
        namespace,
        "invoke",
        "function",
        ["outer"],
        ["string"],
        "string"
      )
    ).toBe("outer:inner")
  })

  test("preserves optional record presence and rejects lone surrogate chars", () => {
    const codec = {
      record: { name: "string", note: { optional: "string" } },
    } as const
    const missing = invokeForeignPure(
      { same: (value: unknown) => value },
      "same",
      "function",
      [{ name: "Mio" }],
      [codec],
      codec
    ) as Record<string, unknown>
    const present = invokeForeignPure(
      { same: (value: unknown) => value },
      "same",
      "function",
      [{ name: "Mio", note: "ready" }],
      [codec],
      codec
    ) as Record<string, unknown>

    expect(Object.hasOwn(missing, "note")).toBe(false)
    expect(present.note).toBe("ready")
    expect(() =>
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        ["\ud800"],
        ["char"],
        "char"
      )
    ).toThrow("one Unicode scalar")
    expect(
      invokeForeignPure(
        { same: (value: unknown) => value },
        "same",
        "function",
        ["𠮷"],
        ["char"],
        "char"
      )
    ).toBe("𠮷")
  })

  test("renders causal JSON frames without losing source byte ranges", async () => {
    const effect = annotateForeignTask(
      invokeForeignTask(
        createForeignTaskModule(async () => ({
          failNow: async () => {
            throw new Error("boom")
          },
        })),
        "failNow",
        "function",
        [],
        [],
        "unit"
      ),
      {
        language: "seseragi",
        function: "main",
        uri: "seseragi://fixture/source-map-rejection/main",
        range: { start: 134, end: 144 },
        generated: false,
      }
    )
    const exit = await run(effect, {})
    expect(exit.kind).toBe("failure")
    if (exit.kind !== "failure") return
    const diagnostic = renderJsErrorDiagnostic(exit.error, () => undefined)
    expect(JSON.parse(diagnostic ?? "null")).toMatchObject({
      schema: 1,
      kind: "TypedFailure",
      phase: "PromiseRejection",
      message: "boom",
      groups: [
        { role: "Thrown", frames: [] },
        {
          role: "Observed",
          frames: [
            {
              language: "seseragi",
              function: "main",
              range: { start: 134, end: 144 },
            },
            { language: "interop", function: "failNow", generated: true },
          ],
        },
      ],
    })
  })

  test("renders generic failures, defects, and cancellation as runtime diagnostics", () => {
    expect(JSON.parse(renderTypedFailureDiagnostic("Nope value"))).toEqual({
      schema: 1,
      kind: "TypedFailure",
      phase: null,
      message: "Nope value",
      groups: [],
    })
    expect(
      JSON.parse(
        renderRuntimeDefectDiagnostic(new Error("defect boom"), () => undefined)
      )
    ).toEqual({
      schema: 1,
      kind: "Defect",
      phase: null,
      message: "defect boom",
      groups: [{ role: "Thrown", frames: [] }],
    })
    expect(JSON.parse(renderCancellationDiagnostic())).toEqual({
      schema: 1,
      kind: "Cancellation",
      phase: null,
      message: "execution cancelled",
      groups: [],
    })

    const external = new Error("outside")
    external.stack =
      "Error: outside\n    at explode (/private/tmp/host.mjs:1:1)"
    expect(
      JSON.parse(
        renderRuntimeDefectDiagnostic(
          external,
          () => 'throw new Error("outside")\n'
        )
      ).groups[0].frames[0]
    ).toMatchObject({
      language: "typescript",
      function: "explode",
      uri: null,
      generated: false,
    })
  })
})
