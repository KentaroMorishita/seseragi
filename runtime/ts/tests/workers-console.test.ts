import { describe, expect, test } from "bun:test"
import { createWorkersConsole } from "../src/workers/console"

function recorded() {
  const lines: Array<readonly [string, string]> = []
  const host = {
    log: (line: string) => lines.push(["log", line]),
    error: (line: string) => lines.push(["error", line]),
  }
  return { lines, ...createWorkersConsole(host) }
}

describe("Workers console", () => {
  test("writes whole lines and keeps the two outputs apart", async () => {
    const { lines, service } = recorded()
    await service.print("a")
    await service.errorLine("e")
    expect(lines).toEqual([["error", "e"]])
    await service.print("b\n\nc")
    expect(lines.slice(1)).toEqual([
      ["log", "ab"],
      ["log", ""],
    ])
  })

  test("flush and close write a line without its newline once", async () => {
    const { lines, service, close } = recorded()
    await service.print("a")
    await service.flush()
    await service.error("b")
    close()
    close()
    expect(lines).toEqual([
      ["log", "a"],
      ["error", "b"],
    ])
  })
})
