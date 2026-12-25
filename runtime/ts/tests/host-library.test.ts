import { describe, expect, test } from "bun:test"
import { type Effect, fail, succeed } from "../src/effect"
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
