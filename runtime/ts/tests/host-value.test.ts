import { describe, expect, test } from "bun:test"
import {
  HostValueError,
  type HostValueShape,
  hostInput,
  hostOutput,
} from "../src/host-value"

const int = { kind: "int" } as const
const string = { kind: "string" } as const

function failure(shape: HostValueShape, value: unknown): HostValueError {
  try {
    hostInput(shape, value, "input[0]")
  } catch (error) {
    if (error instanceof HostValueError) return error
    throw error
  }
  throw new Error("the value was accepted")
}

describe("host values (spec 7.12)", () => {
  test("checks Int and turns negative zero into zero", () => {
    expect(Object.is(hostInput(int, -0, "x"), 0)).toBe(true)
    for (const value of [1.5, Number.NaN, 2 ** 53, "1", 1n, undefined]) {
      expect(failure(int, value).expected).toBe("a safe integer")
    }
  })

  test("checks the other primitive types", () => {
    const cases: ReadonlyArray<[HostValueShape, unknown, unknown]> = [
      [{ kind: "unit" }, undefined, null],
      [{ kind: "bool" }, true, 0],
      [{ kind: "float" }, 1.5, Number.POSITIVE_INFINITY],
      [string, "水😀", "\ud800"],
      [{ kind: "char" }, "😀", "ab"],
      [{ kind: "bigint" }, 1n, 1],
    ]
    for (const [shape, valid, wrong] of cases) {
      expect(hostInput(shape, valid, "x")).toBe(valid)
      expect(failure(shape, wrong).path).toBe("input[0]")
    }
  })

  test("names the place of a wrong value but not the value", () => {
    const shape: HostValueShape = {
      kind: "record",
      fields: [
        {
          name: "users",
          shape: {
            kind: "array",
            element: {
              kind: "record",
              fields: [{ name: "name", shape: string }],
            },
          },
        },
      ],
    }
    const error = failure(shape, { users: [{ name: "a" }, { name: 90210 }] })
    expect(error.path).toBe("input[0].users[1].name")
    expect(error.message).not.toContain("90210")
  })

  test("copies records and arrays and leaves unknown fields out", () => {
    const shape: HostValueShape = {
      kind: "record",
      fields: [
        { name: "tags", shape: { kind: "array", element: string } },
        { name: "note", optional: true, shape: string },
      ],
    }
    const source = { tags: ["a"], extra: 1 }
    const copy = hostInput(shape, source, "x")
    source.tags.push("b")
    expect(copy).toEqual({ tags: ["a"] })
    expect(failure(shape, { note: "n" }).path).toBe("input[0].tags")
  })

  test("rejects a hole in an array and a tuple of another length", () => {
    // biome-ignore lint/suspicious/noSparseArray: the hole is under test
    expect(failure({ kind: "array", element: int }, [1, , 2]).path).toBe(
      "input[0][1]"
    )
    expect(failure({ kind: "tuple", elements: [int, int] }, [1]).expected).toBe(
      "a tuple of length 2"
    )
  })

  test("checks the tag and the payload of an ADT", () => {
    const maybe: HostValueShape = {
      kind: "adt",
      variants: { Nothing: null, Just: int },
    }
    expect(hostInput(maybe, { tag: "Just", value: 1 }, "x")).toEqual({
      tag: "Just",
      value: 1,
    })
    expect(hostInput(maybe, { tag: "Nothing", value: 1 }, "x")).toEqual({
      tag: "Nothing",
    })
    expect(failure(maybe, { tag: "toString" }).path).toBe("input[0].tag")
    expect(failure(maybe, { tag: "Just" }).path).toBe("input[0].value")
  })

  test("converts a list that is longer than the call stack", () => {
    let value: unknown = { tag: "Empty" }
    for (let index = 0; index < 200_000; index += 1) {
      value = { tag: "Cons", head: index, tail: value }
    }
    const shape: HostValueShape = { kind: "list", element: int }
    expect(hostOutput(shape, value, "x")).toMatchObject({ head: 199_999 })

    const cycle: Record<string, unknown> = { tag: "Cons", head: 1 }
    cycle.tail = cycle
    expect(failure(shape, cycle).expected).toBe("a list that ends")
  })

  test("follows a type that refers to itself", () => {
    const tree: HostValueShape = {
      kind: "adt",
      variants: {
        Leaf: null,
        Node: {
          kind: "tuple",
          elements: [{ kind: "lazy", shape: () => tree }, int],
        },
      },
    }
    const leaf = { tag: "Leaf" }
    const value = { tag: "Node", value: [leaf, 1] }
    expect(hostInput(tree, value, "x")).toEqual(value)
    expect(failure(tree, { tag: "Node", value: [{ tag: "No" }, 1] }).path).toBe(
      "input[0].value[0].tag"
    )
  })

  test("shows the tag of a newtype in both profiles", () => {
    for (const erased of [false, true]) {
      const shape: HostValueShape = {
        kind: "newtype",
        tag: "Id",
        payload: int,
        erased,
      }
      const inside = erased ? 7 : { tag: "Id", value: 7 }
      const outside = { tag: "Id", value: 7 }
      expect(hostInput(shape, outside, "x")).toEqual(inside)
      expect(hostOutput(shape, inside, "x")).toEqual(outside)
    }
  })

  test("takes back only the structs and opaque values it gave out", () => {
    const struct = (type: string): HostValueShape => ({
      kind: "struct",
      type,
      fields: [{ name: "x", shape: int }],
    })
    const inside = { x: 1 }
    const outside = hostOutput(struct("app::Point"), inside, "x")
    expect(outside).toEqual({ x: 1 })
    expect(hostInput(struct("app::Point"), outside, "x")).toBe(inside)
    expect(failure(struct("app::Point"), { x: 1 }).path).toBe("input[0]")
    expect(failure(struct("app::Other"), outside).path).toBe("input[0]")

    const token = hostOutput({ kind: "opaque", type: "app::Key" }, "k-1", "x")
    expect(token).toEqual({})
    expect(hostInput({ kind: "opaque", type: "app::Key" }, token, "x")).toBe(
      "k-1"
    )
  })

  test("passes the value of a type parameter through", () => {
    const value = new Date(0)
    expect(hostInput({ kind: "parameter" }, value, "x")).toBe(value)
  })
})
