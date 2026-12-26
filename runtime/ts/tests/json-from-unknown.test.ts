import { expect, test } from "bun:test"
import { runInNewContext } from "node:vm"
import { run } from "../src/effect"
import {
  maybeToNullOr,
  maybeToUndefinedOr,
  nullOrToMaybe,
  undefinedOrToMaybe,
} from "../src/foreign"
import { type DecodeError, fromUnknown, stringify } from "../src/json"
import { Just, Nothing } from "../src/sum"

async function read(value: unknown): Promise<string | DecodeError> {
  const exit = await run(fromUnknown(value), {})
  if (exit.kind === "success") return stringify(exit.value)
  if (exit.kind === "failure") return exit.error
  throw new Error(`unexpected ${exit.kind}`)
}

function nested(depth: number): unknown {
  let value: unknown = 1
  for (let level = 0; level < depth; level++) value = [value]
  return value
}

test("json.fromUnknown copies the values that JSON can hold", async () => {
  for (const [value, text] of [
    [null, "null"],
    [true, "true"],
    [-0, "0"],
    [1.5e21, "1500000000000000000000"],
    [1e-7, "0.0000001"],
    ["é😀", '"é😀"'],
    [[1, "a", [null]], '[1,"a",[null]]'],
    [{ b: 1, a: undefined, c: { d: [] } }, '{"b":1,"c":{"d":[]}}'],
    [Object.assign(Object.create(null), { a: 1 }), '{"a":1}'],
    [JSON.parse('{"__proto__":{"x":1}}'), '{"__proto__":{"x":1}}'],
    [{ a: 1, [Symbol("ignored")]: 2 }, '{"a":1}'],
  ] as const) {
    expect(await read(value)).toBe(text)
  }
  const shared = { x: 1 }
  expect(await read([shared, shared])).toBe('[{"x":1},{"x":1}]')
  expect(await read(nested(1024))).toBeString()
})

test("json.fromUnknown accepts foreign objects and derived arrays", async () => {
  const foreign = runInNewContext("({ a: [1] })")
  expect(Object.getPrototypeOf(foreign)).not.toBe(Object.prototype)
  expect(await read(foreign)).toBe('{"a":[1]}')
  class Numbers extends Array<number> {
    extra = true
  }
  expect(await read(new Numbers(1, 2))).toBe("[1,2]")
})

test("json.fromUnknown accepts dictionaries with an empty root prototype", async () => {
  const dictionary = runInNewContext(`
    function NullObject() {}
    NullObject.prototype = Object.create(null)
    new NullObject()
  `)
  dictionary.name = "Seseragi"
  expect(await read(dictionary)).toBe('{"name":"Seseragi"}')
  expect(await read(Object.create(Object.create(null)))).toBe("{}")
})

test("json.fromUnknown ignores the local Object.prototype constructor", async () => {
  const original = Object.getOwnPropertyDescriptor(
    Object.prototype,
    "constructor"
  )
  if (!original) throw new Error("missing constructor")
  let calls = 0
  try {
    Object.defineProperty(Object.prototype, "constructor", {
      configurable: true,
      get() {
        calls++
        return undefined
      },
    })
    expect(await read({ a: 1 })).toBe('{"a":1}')
  } finally {
    Object.defineProperty(Object.prototype, "constructor", original)
  }
  expect(calls).toBe(0)
})

test("json.fromUnknown rejects custom root prototypes without calling getters", async () => {
  const root = runInNewContext(`
    new (class extends null {
      constructor() { return Object.create(new.target.prototype) }
      hasOwnProperty() { return true }
    })()
  `)
  let calls = 0
  const accessor = Object.defineProperty(Object.create(null), "constructor", {
    get() {
      calls++
      return Object
    },
  })
  const borrowed = Object.assign(Object.create(null), { constructor: Object })
  for (const value of [
    root,
    Object.create(Object.assign(Object.create(null), { [Symbol()]: true })),
    Object.create(
      Object.defineProperty(Object.create(null), "x", { value: 1 })
    ),
    Object.create(accessor),
    Object.create(borrowed),
  ]) {
    expect(await read({ a: [value] })).toEqual({
      path: [
        { tag: "JsonField", value: "a" },
        { tag: "JsonIndex", value: 0 },
      ],
      kind: { tag: "InvalidJsonValue", value: "object must be a plain object" },
    })
  }
  expect(calls).toBe(0)
})

test("json.fromUnknown reports where a value is not JSON", async () => {
  const cyclic: Record<string, unknown> = { list: [] }
  ;(cyclic.list as unknown[]).push(cyclic)
  const throwing = new Proxy(
    {},
    {
      ownKeys: () => {
        throw new Error("trap")
      },
    }
  )
  for (const [value, message] of [
    [() => 1, "function is not a JSON value"],
    [1n, "bigint is not a JSON value"],
    [Number.NaN, "number must be finite"],
    ["\ud800", "string contains an unpaired surrogate"],
    [new Date(0), "object must be a plain object"],
    [new Map(), "object must be a plain object"],
    [throwing, "the host threw while the value was read"],
  ] as const) {
    expect(await read({ a: [value] })).toEqual({
      path: [
        { tag: "JsonField", value: "a" },
        { tag: "JsonIndex", value: 0 },
      ],
      kind: {
        tag: "InvalidJsonValue",
        value: message,
      },
    })
  }
  const failure = (path: DecodeError["path"], value: string) => ({
    path,
    kind: { tag: "InvalidJsonValue", value },
  })
  const undefinedValue = "undefined is not a JSON value"
  expect(await read(undefined)).toEqual(failure([], undefinedValue))
  expect(await read([1, undefined])).toEqual(
    failure([{ tag: "JsonIndex", value: 1 }], undefinedValue)
  )
  expect(await read(new Array(1))).toEqual(
    failure([{ tag: "JsonIndex", value: 0 }], undefinedValue)
  )
  expect(await read(cyclic)).toEqual(
    failure(
      [
        { tag: "JsonField", value: "list" },
        { tag: "JsonIndex", value: 0 },
      ],
      "value contains itself"
    )
  )
  let called = false
  const getter = {
    get secret() {
      called = true
      return 1
    },
  }
  expect(await read(getter)).toEqual(
    failure(
      [{ tag: "JsonField", value: "secret" }],
      "getter is not a JSON value"
    )
  )
  expect(called).toBe(false)
  expect(await read(nested(1025))).toMatchObject({
    kind: { value: "JSON nesting exceeds 1024 levels" },
  })
})

test("json.fromUnknown reads the value when the Effect runs", async () => {
  const value = { count: 1 }
  const effect = fromUnknown(value)
  value.count = 2
  const exit = await run(effect, {})
  expect(exit.kind === "success" && stringify(exit.value)).toBe('{"count":2}')
})

test("nullish boundary values convert to and from Maybe", () => {
  expect(nullOrToMaybe(null)).toEqual(Nothing)
  expect(nullOrToMaybe(0)).toEqual(Just(0))
  expect(undefinedOrToMaybe(undefined)).toEqual(Nothing)
  expect(undefinedOrToMaybe<number | null>(null)).toEqual(Just(null))
  expect(maybeToNullOr(Nothing)).toBeNull()
  expect(maybeToNullOr(Just(1))).toBe(1)
  expect(maybeToUndefinedOr(Nothing)).toBeUndefined()
  expect(maybeToUndefinedOr(Just("a"))).toBe("a")
})
