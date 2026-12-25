import { expect, test } from "bun:test"
import { fromArray } from "../src/list"
import type { LogEvent, LogValue } from "../src/logger-service"
import {
  logEventDebug,
  logEventShow,
  logValueDebug,
  logValueShow,
} from "../src/show"

const event: LogEvent = {
  level: { tag: "LogInfo" },
  message: "a\nb",
  fields: fromArray<readonly [string, LogValue]>([
    ["user", { tag: "LogString", value: "mio" }],
    ["left", { tag: "LogInt", value: -2 }],
  ]),
}

test("a log value shows its constructor and payload", () => {
  expect(logValueShow.show({ tag: "LogFloat", value: 1 })).toBe("LogFloat 1.0")
  expect(logValueShow.show({ tag: "LogInt", value: -1 })).toBe("LogInt (-1)")
  expect(logValueDebug.debug({ tag: "LogString", value: 'a"b' })).toBe(
    'LogString "a\\"b"'
  )
})

test("a log event shows every field, and Debug quotes the strings", () => {
  expect(logEventShow.show(event)).toBe(
    "LogEvent { level: LogInfo, message: a\nb, fields: `[(user, LogString mio), (left, LogInt (-2))] }"
  )
  expect(logEventDebug.debug(event)).toBe(
    'LogEvent { level: LogInfo, message: "a\\nb", fields: `[("user", LogString "mio"), ("left", LogInt (-2))] }'
  )
})
