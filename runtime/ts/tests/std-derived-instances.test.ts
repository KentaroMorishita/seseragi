import { describe, expect, test } from "bun:test"
import {
  childOutputChannelOrd,
  floatParseErrorEq,
  httpVersionOrd,
  testFailureEq,
} from "../src/equality"
import {
  floatParseErrorShow,
  httpVersionShow,
  intPowerErrorShow,
  roundingModeShow,
  testFailureShow,
} from "../src/show"
import { Just, Nothing } from "../src/sum"

const failure = (expected: string) =>
  Object.freeze({
    tag: "AssertionFailed" as const,
    value: Object.freeze({
      message: 'differ "x"',
      expected: Just(expected),
      actual: Nothing,
    }),
  })

describe("derived standard instances", () => {
  test("show the constructor and its payload", () => {
    expect(roundingModeShow.show({ tag: "HalfEven" })).toBe("HalfEven")
    expect(
      intPowerErrorShow.show({ tag: "NegativeIntExponent", value: -2 })
    ).toBe("NegativeIntExponent (-2)")
    expect(
      floatParseErrorShow.show({ tag: "InvalidFloat", value: { offset: 1 } })
    ).toBe("InvalidFloat { offset: 1 }")
    expect(httpVersionShow.show({ tag: "Http1_1" })).toBe("Http1_1")
    expect(testFailureShow.show(failure("1"))).toBe(
      'AssertionFailed { message: "differ \\"x\\"", expected: Just "1", actual: Nothing }'
    )
  })

  test("compare declared fields and Maybe payloads", () => {
    const wider = { tag: "InvalidFloat", value: { offset: 1, extra: 9 } }
    expect(
      floatParseErrorEq.eq(wider)({ tag: "InvalidFloat", value: { offset: 1 } })
    ).toBe(true)
    expect(testFailureEq.eq(failure("1"))(failure("1"))).toBe(true)
    expect(testFailureEq.eq(failure("1"))(failure("2"))).toBe(false)
  })

  test("order enumerations by declaration", () => {
    expect(
      childOutputChannelOrd.compare({ tag: "ChildStdout" })({
        tag: "ChildStderr",
      }).tag
    ).toBe("Less")
    expect(
      httpVersionOrd.compare({ tag: "Http3" })({ tag: "Http1_0" }).tag
    ).toBe("Greater")
    expect(httpVersionOrd.eq({ tag: "Http2" })({ tag: "Http2" })).toBe(true)
  })
})
