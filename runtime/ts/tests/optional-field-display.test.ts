import { expect, test } from "bun:test"
import {
  intDebug,
  intShow,
  recordDebug,
  recordShow,
  renderShow,
} from "../src/show"

test("the value of an optional field is shown as the payload of Just", () => {
  const show = recordShow<{ a: number; b?: number }>(
    ["a", "b"],
    [false, true],
    intShow,
    intShow
  )
  expect(show.show({ a: -1, b: -2 })).toBe("{ a: -1, b?: Just (-2) }")
  expect(show.show({ a: 1, b: 2 })).toBe("{ a: 1, b?: Just 2 }")
  expect(show.show({ a: 1 })).toBe("{ a: 1, b?: Nothing }")
  expect(renderShow(show, { a: 1, b: -2 }, { layout: "multiline" })).toBe(
    "{\n  a: 1,\n  b?: Just\n    (-2)\n}"
  )
  const debug = recordDebug<{ b?: number }>(["b"], [true], intDebug)
  expect(debug.debug({ b: -2 })).toBe("{ b?: Just (-2) }")
})
