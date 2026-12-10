import { describe, expect, test } from "bun:test"
import {
  childExitStatusEq,
  childOutputChannelOrd,
  decodeErrorEq,
  fileSystemOperationOrd,
  fileTypeOrd,
  floatParseErrorEq,
  httpVersionOrd,
  jsonParseErrorEq,
  jsonReadErrorEq,
  processErrorEq,
  processSignalOrd,
  testFailureEq,
  writeModeEq,
} from "../src/equality"
import {
  decodeErrorShow,
  floatParseErrorShow,
  httpVersionShow,
  intPowerErrorShow,
  jsonReadErrorShow,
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

describe("std/json error instances", () => {
  const path = [
    { tag: "JsonField", value: "items" },
    { tag: "JsonIndex", value: -1 },
  ] as const
  const decode = (index: number) => ({
    path: [{ tag: "JsonIndex", value: index }],
    kind: { tag: "ExpectedJsonType", value: "number" },
  })

  test("show nested paths and payloads", () => {
    expect(
      decodeErrorShow.show({
        path,
        kind: { tag: "UnknownJsonTag", value: 'a "b"' },
      })
    ).toBe(
      'DecodeError { path: [JsonField "items", JsonIndex (-1)], kind: UnknownJsonTag "a \\"b\\"" }'
    )
    expect(
      jsonReadErrorShow.show({
        tag: "JsonSyntaxFailure",
        value: {
          tag: "DuplicateJsonField",
          value: { path: [], field: "a" },
        },
      })
    ).toBe('JsonSyntaxFailure (DuplicateJsonField { path: [], field: "a" })')
    expect(
      jsonReadErrorShow.show({ tag: "JsonDecodeFailure", value: decode(0) })
    ).toBe(
      'JsonDecodeFailure DecodeError { path: [JsonIndex 0], kind: ExpectedJsonType "number" }'
    )
  })

  test("compare paths element by element and only declared fields", () => {
    expect(decodeErrorEq.eq(decode(0))(decode(0))).toBe(true)
    expect(decodeErrorEq.eq(decode(0))(decode(1))).toBe(false)
    const syntax = (extra: object) => ({
      tag: "JsonSyntaxFailure",
      value: {
        tag: "InvalidJsonSyntax",
        value: { offset: 3, message: "m", ...extra },
      },
    })
    expect(jsonReadErrorEq.eq(syntax({ extra: 9 }))(syntax({}))).toBe(true)
    expect(
      jsonParseErrorEq.eq({
        tag: "DuplicateJsonField",
        value: { path, field: "a" },
      })({ tag: "DuplicateJsonField", value: { path: [...path], field: "a" } })
    ).toBe(true)
  })
})

describe("filesystem and process instances", () => {
  test("order enumerations by declaration", () => {
    expect(
      fileTypeOrd.compare({ tag: "Directory" })({ tag: "SymbolicLink" }).tag
    ).toBe("Less")
    expect(
      fileSystemOperationOrd.compare({ tag: "CreateTemporary" })({
        tag: "ReadFile",
      }).tag
    ).toBe("Greater")
    expect(
      processSignalOrd.compare({ tag: "User1" })({ tag: "User1" }).tag
    ).toBe("Equal")
    expect(writeModeEq.eq({ tag: "Append" })({ tag: "CreateNew" })).toBe(false)
  })

  test("compare a ProcessSignal payload by its constructor", () => {
    const unsupported = (tag: string) => ({
      tag: "UnsupportedProcessSignal",
      value: { tag },
    })
    expect(
      processErrorEq.eq(unsupported("Hangup"))(unsupported("Hangup"))
    ).toBe(true)
    expect(processErrorEq.eq(unsupported("Hangup"))(unsupported("Quit"))).toBe(
      false
    )
    expect(
      childExitStatusEq.eq({ tag: "ChildExited", value: 0 })({
        tag: "ChildExited",
        value: 0,
      })
    ).toBe(true)
  })
})
