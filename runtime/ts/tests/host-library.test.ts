import { describe, expect, test } from "bun:test"
import { atSource, type Effect, fail, succeed } from "../src/effect"
import { libraryEffect, libraryFunction } from "../src/host-library"
import { HostValueError } from "../src/host-value"

const int = { kind: "int" } as const
const string = { kind: "string" } as const

type LibraryCall = Effect<Record<string, never>, unknown, unknown>

const add = libraryFunction({
  name: "add",
  parameters: [int, int],
  success: int,
  call: (x: number, y: number) => x + y,
})

function thrown(run: () => unknown): unknown {
  try {
    run()
  } catch (error) {
    return error
  }
  throw new Error("nothing was thrown")
}

describe("library functions", () => {
  test("take their arguments side by side and normalize negative zero", () => {
    expect(add(1, 2)).toBe(3)
    expect(Object.is(add(-0, -0), 0)).toBe(true)
  })

  test("reject wrong arguments without naming their values", () => {
    for (const input of [[1.5, 2], ["secret", 2], [1], [1, 2, 3]]) {
      const error = thrown(() => add(...input))
      expect(error).toBeInstanceOf(HostValueError)
      expect((error as Error).message).not.toContain("secret")
    }
  })

  test("report an argument that cannot be read as a wrong argument", () => {
    const name = libraryFunction({
      name: "name",
      parameters: [
        { kind: "record", fields: [{ name: "name", shape: string }] },
      ],
      success: string,
      call: (value: { name: string }) => value.name,
    })
    const error = thrown(() =>
      name({
        get name() {
          throw new Error("secret")
        },
      })
    )
    expect(error).toBeInstanceOf(HostValueError)
    expect((error as Error).message).not.toContain("secret")
  })

  test("treat a result outside its type as a defect", () => {
    const error = thrown(() => add(Number.MAX_SAFE_INTEGER, 1))
    expect(error).not.toBeInstanceOf(HostValueError)
    expect((error as Error).message).toBe(
      "add returned a value without its declared type"
    )
  })
})

describe("library effects", () => {
  const divide = libraryEffect({
    name: "divide",
    parameters: [int, int],
    failure: string,
    success: int,
    call: (x: number, y: number) =>
      (y === 0 ? fail("zero") : succeed(x / y)) as LibraryCall,
  })

  test("resolve to an Either", async () => {
    expect(await divide(6, 2)).toEqual({ tag: "Right", value: 3 })
    expect(await divide(6, 0)).toEqual({ tag: "Left", value: "zero" })
  })

  test("resolve a Task to its value", async () => {
    const task = libraryEffect({
      name: "task",
      parameters: [],
      failure: null,
      success: int,
      call: () => succeed(7) as LibraryCall,
    })
    expect(await task()).toBe(7)
  })

  test("reject wrong arguments instead of throwing", async () => {
    const result = divide("6", 2)
    expect(result).toBeInstanceOf(Promise)
    expect(await result.catch((error) => error)).toBeInstanceOf(HostValueError)
  })

  test("reject a defect with its own error", async () => {
    const defect = new Error("defect")
    const broken = libraryEffect({
      name: "broken",
      parameters: [],
      failure: string,
      success: int,
      call: () => {
        throw defect
      },
    })
    expect(await broken().catch((error) => error)).toBe(defect)
  })
})

describe("trait dictionaries", () => {
  type Eq = { eq: (left: unknown) => (right: unknown) => boolean }
  const a = { kind: "parameter" } as const
  const eq = {
    methods: [
      {
        method: "eq",
        name: "equals",
        parameters: [a, a],
        success: { kind: "bool" },
      },
    ],
  } as const
  const source = { file: "api.ssrg", line: 1, column: 1 } as never
  const same = libraryFunction({
    name: "same",
    dictionaries: [eq],
    parameters: [a, a],
    success: { kind: "bool" },
    call: (left: unknown, right: unknown, dictionary: Eq) =>
      atSource(source, () => dictionary.eq(left)(right), false),
  })

  test("come first and keep their receiver", () => {
    const byId = {
      calls: 0,
      equals(left: { id: number }, right: { id: number }) {
        this.calls += 1
        return left.id === right.id
      },
    }
    expect(same(byId, { id: 1 }, { id: 1 })).toBe(true)
    expect(same(byId, { id: 1 }, { id: 2 })).toBe(false)
    expect(byId.calls).toBe(2)
  })

  test("are checked before the function runs", () => {
    for (const [input, path] of [
      [[null, 1, 1], "arguments[0]"],
      [[{}, 1, 1], "arguments[0].equals"],
      [[{ equals: 1 }, 1, 1], "arguments[0].equals"],
      [[{ equals: () => true }, 1], "arguments"],
    ] as const) {
      const error = thrown(() => same(...input))
      expect(error).toBeInstanceOf(HostValueError)
      expect((error as HostValueError).path).toBe(path)
    }
  })

  test("report a wrong result without its value and pass exceptions on", () => {
    const wrong = thrown(() => same({ equals: () => "secret" }, 1, 1))
    expect(wrong).toBeInstanceOf(HostValueError)
    expect((wrong as HostValueError).path).toBe(
      "same arguments[0].equals result"
    )
    expect((wrong as Error).message).not.toContain("secret")
    const own = new Error("own")
    expect(
      thrown(() =>
        same(
          {
            equals() {
              throw own
            },
          },
          1,
          1
        )
      )
    ).toBe(own)
  })

  test("reject a Promise with the same errors and are read once", async () => {
    const later = libraryEffect({
      name: "later",
      dictionaries: [eq],
      parameters: [a, a],
      failure: null,
      success: { kind: "bool" },
      call:
        (left: unknown, right: unknown, dictionary: Eq): LibraryCall =>
        async (environment, context) => {
          await Bun.sleep(1)
          return atSource(
            source,
            () => succeed(dictionary.eq(left)(right)),
            true
          )(environment, context)
        },
    })
    const wrong = await later({ equals: () => 1 }, 1, 1).catch(
      (error: unknown) => error
    )
    expect(wrong).toBeInstanceOf(HostValueError)
    const dictionary = { equals: () => true }
    const pending = later(dictionary, 1, 2)
    dictionary.equals = () => false
    expect(await pending).toBe(true)
  })
})

describe("function parameters", () => {
  const apply = libraryFunction({
    name: "apply",
    callbacks: [
      {
        index: 0,
        parameters: [{ kind: "int" }, { kind: "int" }],
        success: { kind: "bool" },
      },
    ],
    parameters: [{ kind: "parameter" }, { kind: "int" }],
    success: { kind: "bool" },
    call: (rule: (left: number) => (right: number) => boolean, value: number) =>
      rule(value)(value + 1),
  })

  test("get all arguments in one call", () => {
    const calls: Array<ReadonlyArray<unknown>> = []
    const rule = (...input: ReadonlyArray<unknown>) => {
      calls.push(input)
      return true
    }
    expect(apply(rule, 1)).toBe(true)
    expect(calls).toEqual([[1, 2]])
  })

  test("report a value that is not a function and a wrong result", () => {
    expect(() => apply(1, 1)).toThrow("arguments[0] must be a function")
    expect(() => apply(() => "secret", 1)).toThrow(
      "apply arguments[0] result must be a boolean"
    )
  })

  test("pass exceptions on", () => {
    const own = new RangeError("own")
    let caught: unknown
    try {
      apply(() => {
        throw own
      }, 1)
    } catch (error) {
      caught = error
    }
    expect(caught).toBe(own)
  })
})
