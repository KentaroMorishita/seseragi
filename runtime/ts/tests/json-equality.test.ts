import { expect, test } from "bun:test"
import { type Json, jsonEq } from "../src/json"

function nested(depth: number, inner: Json): Json {
  let value = inner
  for (let index = 0; index < depth; index += 1) {
    value = { tag: "JsonArray", value: [value] }
  }
  return value
}

test("Json equality does not use the call stack for nesting", () => {
  const same = nested(200_000, { tag: "JsonBool", value: true })
  const other = nested(200_000, { tag: "JsonBool", value: false })
  expect(
    jsonEq.eq(same)(nested(200_000, { tag: "JsonBool", value: true }))
  ).toBe(true)
  expect(jsonEq.eq(same)(other)).toBe(false)
})
