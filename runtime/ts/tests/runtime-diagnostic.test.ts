import { expect, test } from "bun:test"
import { defectWithSuppressed } from "../src/cleanup-defect"
import {
  acquireRelease,
  atSource,
  createEffectExecution,
  defer,
  die,
  type Effect,
  EffectCancellation,
  fail,
  flatMap,
  run,
  scoped,
  succeed,
} from "../src/effect"
import {
  renderDiagnosticFrames,
  renderRuntimeDefectDiagnostic,
  renderRuntimeDefectText,
} from "../src/foreign"
import { add, divide, multiply, power, remainder, subtract } from "../src/int"
import {
  locateRuntimeDefect,
  type RuntimeSource,
} from "../src/runtime-diagnostic"

const inner: RuntimeSource = {
  file: "例-🙂.ssrg",
  line: 3,
  column: 25,
  uri: "seseragi://fixture/inner",
  start: 42,
  end: 47,
  function: "divideAll",
}
const outer: RuntimeSource = { ...inner, line: 9, column: 7 }

test("integer arithmetic attaches its own source without a surrounding call", () => {
  for (const [operation, left, right, message] of [
    [add, Number.MAX_SAFE_INTEGER, 1, "overflow"],
    [subtract, Number.MIN_SAFE_INTEGER, 1, "overflow"],
    [multiply, Number.MAX_SAFE_INTEGER, 2, "overflow"],
    [divide, 1, 0, "division by zero"],
    [remainder, 1, 0, "remainder by zero"],
    [power, 1, -1, "negative exponent"],
  ] as const) {
    let observed: unknown
    try {
      operation(left, right, inner)
    } catch (error) {
      observed = error
    }
    expect(renderRuntimeDefectText(observed)).toBe(
      `例-🙂.ssrg:3:25: Seseragi Defect: Seseragi Int ${message}\n`
    )
  }
})

test("suppressed cleanup defects retain their individual source positions", () => {
  const located = (source: RuntimeSource, message: string): unknown => {
    try {
      atSource(
        source,
        () => {
          throw Object.freeze(new Error(message))
        },
        false
      )
    } catch (error) {
      return error
    }
    throw new Error("expected a defect")
  }
  const first = located(inner, "body")
  const second = located(outer, "finalizer")
  expect(renderRuntimeDefectText(defectWithSuppressed([first, second]))).toBe(
    "例-🙂.ssrg:3:25: Seseragi Defect: body\n" +
      "例-🙂.ssrg:9:7: Seseragi suppressed Defect: finalizer\n"
  )
})

test("reports the innermost source without changing a thrown error's identity", () => {
  const error = Object.freeze(new RangeError("division by zero"))
  let observed: unknown
  try {
    atSource(
      outer,
      () =>
        atSource(
          inner,
          () => {
            throw error
          },
          false
        ),
      false
    )
  } catch (failure) {
    observed = failure
  }
  expect(observed).toBe(error)
  expect(renderRuntimeDefectText(observed)).toBe(
    "例-🙂.ssrg:3:25: Seseragi Defect: division by zero\n"
  )
  expect(
    JSON.parse(renderRuntimeDefectDiagnostic(observed, () => undefined))
  ).toEqual({
    schema: 1,
    kind: "Defect",
    phase: null,
    message: "division by zero",
    groups: [
      {
        role: "Thrown",
        frames: [
          {
            language: "seseragi",
            function: "divideAll",
            uri: "seseragi://fixture/inner",
            range: { start: 42, end: 47 },
            generated: false,
          },
        ],
      },
    ],
  })
})

test("a source without a function name renders null", () => {
  const { function: _name, ...unnamed } = inner
  let observed: unknown
  try {
    divide(1, 0, unnamed)
  } catch (error) {
    observed = error
  }
  expect(
    JSON.parse(renderRuntimeDefectDiagnostic(observed, () => undefined))
      .groups[0].frames[0].function
  ).toBeNull()
})

test("keeps primitive defects readable and handles missing source information", () => {
  for (const value of ["message", undefined, null, 0]) {
    try {
      atSource(
        inner,
        () => {
          throw value
        },
        false
      )
      throw new Error("expected a primitive defect")
    } catch (error) {
      expect(renderRuntimeDefectText(error)).toBe(
        `例-🙂.ssrg:3:25: Seseragi Defect: ${String(value)}\n`
      )
    }
  }
  expect(renderRuntimeDefectText(new Error("host defect"))).toBe(
    "Seseragi Defect: host defect\n"
  )
})

test("located Effects stay cold and retain their source on every execution", async () => {
  let calls = 0
  const work = atSource(
    outer,
    () =>
      defer(() => {
        calls++
        return atSource(inner, () => die("cold defect"), true)
      }),
    true
  )
  expect(calls).toBe(0)
  for (let index = 0; index < 2; index++) {
    let defect: unknown
    try {
      await run(work, {})
    } catch (error) {
      defect = error
    }
    expect(renderRuntimeDefectText(defect)).toBe(
      "例-🙂.ssrg:3:25: Seseragi Defect: cold defect\n"
    )
  }
  expect(calls).toBe(2)
})

test("located bind plans remain stack safe across 100,000 stages", async () => {
  let work: Effect<unknown, never, number> = succeed(0)
  for (let index = 0; index < 100_000; index++) {
    const previous = work
    work = atSource(
      inner,
      () => flatMap(previous, (value) => succeed(value + 1)),
      true
    )
  }
  expect(await run(work, {})).toEqual({ kind: "success", value: 100_000 })
})

test("a continuation's defect uses its own position after a located bind source", async () => {
  const work = atSource(
    outer,
    () =>
      flatMap(
        atSource(inner, () => succeed(1), true),
        () => () => {
          throw new Error("continuation defect")
        }
      ),
    true
  )
  try {
    await run(work, {})
    throw new Error("expected a defect")
  } catch (error) {
    expect(renderRuntimeDefectText(error)).toBe(
      "例-🙂.ssrg:9:7: Seseragi Defect: continuation defect\n"
    )
  }
})

test("source tracking preserves typed failure, cancellation and LIFO finalizers", async () => {
  for (const outcome of ["failure", "defect", "cancel"] as const) {
    const execution = createEffectExecution()
    const events: string[] = []
    const payload = { message: "expected" }
    const resource = (name: string) =>
      atSource(
        inner,
        () =>
          acquireRelease(succeed(name), () => () => {
            events.push(name)
          }),
        true
      )
    const work = atSource(
      outer,
      () =>
        scoped(
          flatMap(resource("outer"), () =>
            flatMap(resource("inner"), () => {
              if (outcome === "failure") return fail(payload)
              if (outcome === "defect")
                return atSource(inner, () => die("defect"), true)
              void execution.cancel()
              return succeed(42)
            })
          )
        ),
      true
    )
    try {
      if (outcome === "failure") {
        expect(await run(work, {}, execution.context)).toEqual({
          kind: "failure",
          error: payload,
        })
      } else if (outcome === "defect") {
        await expect(run(work, {}, execution.context)).rejects.toThrow("defect")
      } else {
        await expect(run(work, {}, execution.context)).rejects.toBeInstanceOf(
          EffectCancellation
        )
      }
    } finally {
      await execution.close()
    }
    expect(events).toEqual(["inner", "outer"])
  }
})

test("Decimal host magnitude limits have a stable located diagnostic", async () => {
  const decimal = await import("../src/decimal")
  const number = await import("../src/number")
  const huge = decimal.parse("1e100000000000000000000000")
  expect(huge.tag).toBe("Right")
  if (huge.tag !== "Right") throw new Error("valid decimal")
  const precision = decimal.context(Number.MAX_SAFE_INTEGER, number.HalfEven)
  expect(precision.tag).toBe("Right")
  if (precision.tag !== "Right") throw new Error("valid precision")
  for (const action of [
    () => decimal.add(huge.value, decimal.fromInt(2)),
    () =>
      decimal.divide(precision.value, decimal.fromInt(1), decimal.fromInt(7)),
  ]) {
    expect(() => atSource(inner, action, false)).toThrow(
      "Decimal canonical spelling exceeds host limits"
    )
    try {
      atSource(inner, action, false)
    } catch (error) {
      expect(renderRuntimeDefectText(error)).toBe(
        "例-🙂.ssrg:3:25: Seseragi Defect: Decimal canonical spelling exceeds host limits\n"
      )
    }
  }
})

test("internal frames show only logical locations and safe names", () => {
  const failure = {
    phase: "PromiseRejection",
    message: "original",
    adapterFrame: { language: "interop", generated: true, function: "failNow" },
    hostStack:
      "Error\n    at async fn (file:///private/secret/dist/packages/demo/fail.js?token=secret#fragment:1:1)",
  }
  const frames = (value: unknown) =>
    renderDiagnosticFrames(value, "TypedFailure", () => "throw err", true)
  expect(frames(failure)).toBe(
    "Thrown\n  [typescript] fn package://demo/fail.js:0-9\nObserved\n  [interop] failNow - generated\n"
  )
  expect(
    frames({
      ...failure,
      hostStack:
        "Error\n    at /private/secret (C:\\Users\\secret\\host.js:1:1)",
    })
  ).toBe(
    "Thrown\n  [typescript] - -:0-9\nObserved\n  [interop] failNow - generated\n"
  )
  expect(
    frames({
      ...failure,
      hostStack: undefined,
      observedFrame: {
        ...inner,
        language: "seseragi",
        function: null,
        uri: "file:///private/secret",
        generated: false,
        range: null,
      },
    })
  ).toContain("[seseragi] - -\n")
})

test("frame expansion cannot mask ordinary failures or unreadable diagnostics", () => {
  for (const value of [
    null,
    "no",
    { phase: "other", message: "no", adapterFrame: null },
    {
      get phase(): never {
        throw new Error("unreadable")
      },
      message: "no",
    },
  ]) {
    for (const internals of [false, true]) {
      expect(
        renderDiagnosticFrames(
          value,
          "TypedFailure",
          () => undefined,
          internals
        )
      ).toBe("")
    }
  }
  expect(
    renderDiagnosticFrames(
      new Error("original"),
      "Defect",
      () => {
        throw new Error("unreadable")
      },
      true
    )
  ).toBe("")
})

test("malformed frame data never becomes text or replaces the summary", () => {
  const summary = "Js.Error(SynchronousThrow): original\n"
  const render = (fields: object) =>
    summary +
    renderDiagnosticFrames(
      {
        phase: "SynchronousThrow",
        message: "original",
        adapterFrame: { language: "interop", function: null, generated: true },
        observedFrame: {
          language: "seseragi",
          function: "main",
          uri: "seseragi://demo/main",
          range: null,
          generated: false,
          ...fields,
        },
      },
      "TypedFailure",
      () => undefined,
      true
    )
  const adapter = "  [interop] - - generated\n"
  for (const fields of [
    { language: "/private/secret" },
    { language: ["interop"] },
    { range: { start: "/private/secret", end: 1 } },
    { range: { start: 0, end: "?secret" } },
    { range: { start: 3, end: 2 } },
    { range: { start: -1, end: 2 } },
    { range: { start: 0, end: 2 ** 53 } },
    { range: { start: 0.1, end: 1 } },
    { generated: "secret" },
  ])
    expect(render(fields)).toBe(`${summary}Observed\n${adapter}`)
  for (const fn of [
    "/private/secret",
    "C:\\secret",
    "fn?secret",
    "fn#secret",
    "https://secret",
  ]) {
    expect(
      render({ function: fn, uri: "package://demo/app?secret#token" })
    ).toBe(`${summary}Observed\n  [seseragi] - package://demo/app\n${adapter}`)
    expect(render({ function: fn, uri: "/private/secret#token" })).toBe(
      `${summary}Observed\n  [seseragi] - -\n${adapter}`
    )
  }
  expect(
    render({
      range: {
        get start(): never {
          throw new Error("broken")
        },
      },
    })
  ).toBe(summary)
})

test("without internals only the calls of the user and one boundary show", () => {
  const frame = (language: string, name: string) => ({
    language,
    function: name,
    uri: language === "interop" ? null : `${language}://demo/main`,
    range: null,
    generated: language === "interop",
  })
  const failure = {
    phase: "BindingLookup",
    message: "missing",
    cause: undefined,
    adapterFrame: { language: "interop", function: "missing", generated: true },
    initiatedFrame: frame("seseragi", "make"),
    observedFrame: { ...frame("seseragi", "main"), uri: "seseragi://demo/app" },
  }
  const render = (value: unknown, internals: boolean) =>
    renderDiagnosticFrames(value, "TypedFailure", () => undefined, internals)
  expect(render(failure, false)).toBe(
    "Initiated\n  [seseragi] make seseragi://demo/main\n" +
      "Observed\n  [seseragi] main seseragi://demo/app\n" +
      "  [interop] missing - generated\n"
  )
  expect(render(failure, true)).toBe(render(failure, false))

  // A call of an unknown file shows its name only, and without one nothing.
  const thrown = (name: string) => ({
    ...failure,
    cause: undefined,
    hostStack: `Error: missing\n    at ${name}/unknown/host.mjs:1:1${name && ")"}`,
  })
  const unknown = (name: string, internals: boolean) =>
    renderDiagnosticFrames(
      thrown(name),
      "TypedFailure",
      () => "fail()",
      internals
    )
  expect(unknown("named (", false)).toContain("  [typescript] named -\n")
  expect(unknown("named (", true)).toContain("  [typescript] named -:0-6\n")
  expect(unknown("", false)).not.toContain("[typescript]")

  // The message of a defect inside Seseragi already names its position.
  const defect = locateRuntimeDefect(new Error("division by zero"), inner)
  const show = (internals: boolean) =>
    renderDiagnosticFrames(defect, "Defect", () => undefined, internals)
  expect(show(false)).toBe("")
  expect(show(true)).toStartWith("Thrown\n  [seseragi] ")
})
