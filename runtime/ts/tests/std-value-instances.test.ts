import { describe, expect, test } from "bun:test"
import { empty, fromUint8Array } from "../src/bytes"
import { createDuration, createInstant } from "../src/clock-value"
import {
  durationEq,
  durationHash,
  durationOrd,
  headersEq,
  responseEq,
} from "../src/equality"
import {
  appendHeader,
  emptyHeaders,
  type Headers,
  Http2,
  status,
} from "../src/http-client"
import {
  bytesShow,
  durationShow,
  headersShow,
  renderShow,
  responseShow,
} from "../src/show"
import {
  atTimeZone,
  createTimeZone,
  zonedDateTimeEq,
  zonedDateTimeShow,
} from "../src/time"

function header(name: string, value: string, headers = emptyHeaders): Headers {
  const result = appendHeader(name, value, headers)
  if (result.tag === "Left") throw new Error(result.value.tag)
  return result.value
}

describe("standard value instances", () => {
  test("durations compare and display exact nanoseconds above the safe integer limit", () => {
    const top = 9223372036854775807n
    const d = createDuration(top)
    expect(durationEq.eq(d)(createDuration(top - 1n))).toBe(false)
    expect(durationShow.show(d)).toBe("9223372036854775807")
  })

  test("durations order and hash by exact nanoseconds", () => {
    const top = createDuration(9223372036854775807n)
    const below = createDuration(9223372036854775806n)
    expect(durationOrd.compare(below)(top).tag).toBe("Less")
    expect(durationOrd.compare(top)(below).tag).toBe("Greater")
    expect(durationOrd.compare(top)(top).tag).toBe("Equal")
    expect(durationHash.hash(createDuration(0n))).toBe(
      durationHash.hash(createDuration(0n))
    )
    expect(durationHash.hash(top)).not.toBe(durationHash.hash(below))
  })

  test("zone snapshots include the version even at the same instant and offset", () => {
    const at = (version: string) =>
      atTimeZone(createInstant(0n), createTimeZone("Europe/Berlin", version))
    const earlier = at("2025a")
    expect(zonedDateTimeEq.eq(earlier)(at("2025a"))).toBe(true)
    expect(zonedDateTimeEq.eq(earlier)(at("2025b"))).toBe(false)
    expect(zonedDateTimeShow.show(earlier)).toBe(
      "1970-01-01T01:00:00+01:00[Europe/Berlin|2025a]"
    )
  })

  test("equal counts hide contents without weakening header and body equality", () => {
    const a = header("Set-Cookie", "secret")
    const b = header("set-cookie", "Secret")
    expect(headersEq.eq(a)(header("set-cookie", "secret"))).toBe(true)
    expect(headersEq.eq(a)(b)).toBe(false)
    expect(headersEq.eq(header("set-cookie", "secret", a))(a)).toBe(false)
    expect(headersShow.show(emptyHeaders)).toBe("0")
    expect(bytesShow.show(empty(undefined))).toBe("0")
    const ok = status(200)
    if (ok.tag === "Left") throw new Error(ok.value.tag)
    const response = {
      head: { version: Http2, status: ok.value, headers: a },
      body: fromUint8Array(Uint8Array.of(97, 98)),
      trailers: a,
    }
    expect(responseEq.eq(response)({ ...response, trailers: b })).toBe(false)
    expect(
      responseEq.eq(response)({
        ...response,
        body: fromUint8Array(Uint8Array.of(97, 99)),
      })
    ).toBe(false)
    expect(renderShow(responseShow, response, { layout: "multiline" })).toBe(
      "Response {\n  head: ResponseHead {\n    version: Http2,\n    status: 200,\n    headers: 1\n  },\n  body: 2,\n  trailers: 1\n}"
    )
  })
})
