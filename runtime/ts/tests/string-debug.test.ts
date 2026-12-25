import { expect, test } from "bun:test"
import * as display from "../src/show"

test("Debug of standard types escapes text like Debug of a String", () => {
  const text = 'a\0\u001b\u007f\u0085"\\\n雪🙂'
  const literal = '"a\\0\\u{1B}\\u{7F}\\u{85}\\"\\\\\\n雪🙂"'
  expect(display.stringDebug.debug(text)).toBe(literal)
  expect(
    display.urlBuildErrorDebug.debug({
      tag: "UnsupportedUrlScheme",
      value: text,
    })
  ).toBe(`UnsupportedUrlScheme ${literal}`)
  expect(
    display.urlBuildErrorShow.show({
      tag: "UnsupportedUrlScheme",
      value: text,
    })
  ).toBe(`UnsupportedUrlScheme ${text}`)
})
