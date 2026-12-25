import { expect, test } from "bun:test"
import * as json from "../src/json"

test("parse refuses text that nests deeper than 1024 levels", () => {
  const nested = (depth: number) => "[".repeat(depth) + "]".repeat(depth)
  expect(json.parse(nested(1024)).tag).toBe("Right")
  for (const text of [
    nested(1025),
    `${"[".repeat(1024)}{"later":1}`,
    "[".repeat(1_000_000),
  ]) {
    expect(json.parse(text)).toEqual({
      tag: "Left",
      value: json.InvalidJsonSyntax({
        offset: 1024,
        message: "JSON nesting exceeds 1024 levels",
      }),
    })
  }
})
