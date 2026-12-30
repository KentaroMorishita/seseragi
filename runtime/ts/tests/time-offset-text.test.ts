import { expect, test } from "bun:test"
import * as time from "../src/time"
import { canonicalTimeZoneId } from "../src/timezone-rules.js"

function parsed(text: string) {
  const result = time.parseOffsetDateTime(text)
  return result.tag === "Right"
    ? time.formatOffsetDateTime(result.value)
    : result.value
}

test("an offset with seconds keeps them in text", () => {
  for (const text of [
    "1799-12-31T19:03:58-04:56:02",
    "2020-01-01T00:00:00+09:00",
    "2020-01-01T00:00:00Z",
  ]) {
    expect(parsed(text)).toBe(text)
  }
  expect(parsed("2020-01-01T00:00:00+09:00:00")).toBe(
    "2020-01-01T00:00:00+09:00"
  )
  for (const [text, offset] of [
    ["2020-01-01T00:00:00+09:60:01", 23],
    ["2020-01-01T00:00:00+00:60", 23],
    ["2020-01-01T00:00:00+00:60x", 23],
    ["2020-01-01T00:00:00-00:99🙂", 23],
    ["2020-01-01T00:00:00+00:60:", 23],
    ["2020-01-01T00:00:00-00:61:1", 23],
    ["2020-01-01T00:00:00-00:00:60🙂", 26],
    ["2020-01-01T00:00:00+00:59:99x", 26],
    ["2020-01-01T00:00:00-00:59:59🙂", 28],
    ["2020-01-01T00:00:00+00:59:6", 27],
    ["2020-01-01T00:00:00.123+00:60x", 27],
    ["2020-01-01T00:🙂:00+00:60x", 14],
    ["2020-01-01T00:00:00+09:00x", 25],
    ["2020-01-01T00:00:00+09:00:", 26],
    ["2020-01-01T00:00:00+09:00:60", 26],
    ["2020-01-01T00:00:00+09:00:1", 27],
  ] as const) {
    expect(parsed(text)).toEqual(time.InvalidDateTimeText({ offset }))
  }
  expect(parsed("2020-01-01T00:00:00+18:00:01")).toEqual(
    time.InvalidUtcOffsetSeconds(64_801)
  )
})

test("a zone name resolves to the name that IANA has", () => {
  for (const [name, canonical] of [
    ["UTC", "Etc/UTC"],
    ["Etc/UCT", "Etc/UTC"],
    ["GMT", "Etc/GMT"],
    ["Europe/Kiev", "Europe/Kyiv"],
    ["Europe/Kyiv", "Europe/Kyiv"],
    ["Asia/Calcutta", "Asia/Kolkata"],
  ] as const) {
    expect(canonicalTimeZoneId(name)).toBe(canonical)
  }
})
