import { describe, expect, test } from "bun:test"
import { analysisHoverAt } from "../src/analysis/hover"
import { createLiveAnalysis } from "../src/analysis/live-analysis"
import type { AnalysisDocument } from "../src/compiler/types"

function document(source: string): AnalysisDocument {
  return {
    schema: 1,
    source,
    module: "playground/main",
    diagnostics: { diagnostics: [] },
    symbols: [],
    symbolOccurrences: [],
    typeOccurrences: [],
    callableOccurrences: [],
    standardLibrary: [],
  }
}

describe("live analysis scheduling", () => {
  test("debounces rapid edits and analyzes only the newest source", async () => {
    const analyzed: string[] = []
    const applied: string[] = []
    const controller = createLiveAnalysis({
      delayMs: 10,
      analyze: async (source) => {
        analyzed.push(source)
        return document(source)
      },
      apply: (_analysis, source) => applied.push(source),
    })

    controller.schedule("first")
    controller.schedule("second")
    controller.schedule("latest")
    await Bun.sleep(25)

    expect(analyzed).toEqual(["latest"])
    expect(applied).toEqual(["latest"])
  })

  test("coalesces edits during analysis and drops the older result", async () => {
    const resolvers = new Map<string, (analysis: AnalysisDocument) => void>()
    const applied: string[] = []
    const controller = createLiveAnalysis({
      delayMs: 0,
      analyze: (source) =>
        new Promise((resolve) => {
          resolvers.set(source, resolve)
        }),
      apply: (_analysis, source) => applied.push(source),
    })

    controller.schedule("old")
    await Bun.sleep(5)
    controller.schedule("intermediate")
    await Bun.sleep(5)
    controller.schedule("new")
    await Bun.sleep(5)
    expect([...resolvers.keys()]).toEqual(["old"])
    resolvers.get("old")?.(document("old"))
    await Bun.sleep(5)
    expect([...resolvers.keys()]).toEqual(["old", "new"])
    expect(applied).toEqual([])
    resolvers.get("new")?.(document("new"))
    await Bun.sleep(5)

    expect(applied).toEqual(["new"])
  })

  test("drops an in-flight result after cancellation", async () => {
    let resolveAnalysis: ((analysis: AnalysisDocument) => void) | undefined
    const applied: string[] = []
    const controller = createLiveAnalysis({
      delayMs: 0,
      analyze: () =>
        new Promise((resolve) => {
          resolveAnalysis = resolve
        }),
      apply: (_analysis, source) => applied.push(source),
    })

    controller.schedule("same revision")
    await Bun.sleep(5)
    controller.cancel()
    resolveAnalysis?.(document("same revision"))
    await Bun.sleep(1)

    expect(applied).toEqual([])
  })

  test("reports adapter failures instead of leaving analysis pending", async () => {
    const errors: unknown[] = []
    const controller = createLiveAnalysis({
      delayMs: 0,
      analyze: async () => document("source"),
      apply: () => {
        throw new Error("broken adapter")
      },
      onError: (error) => errors.push(error),
    })

    controller.schedule("source")
    await Bun.sleep(5)

    expect(errors).toHaveLength(1)
    expect(errors[0]).toBeInstanceOf(Error)
    expect((errors[0] as Error).message).toBe("broken adapter")
  })

  test("keeps identical source requests separated by file identity", async () => {
    const resolvers: ((analysis: AnalysisDocument) => void)[] = []
    const applied: (string | undefined)[] = []
    const controller = createLiveAnalysis({
      delayMs: 0,
      analyze: () =>
        new Promise((resolve) => {
          resolvers.push(resolve)
        }),
      apply: (_analysis, _source, identity) => applied.push(identity),
    })

    controller.schedule("same source", "one.ssrg")
    await Bun.sleep(5)
    controller.schedule("same source", "two.ssrg")
    await Bun.sleep(5)
    resolvers[0]?.(document("same source"))
    await Bun.sleep(5)
    resolvers[1]?.(document("same source"))
    await Bun.sleep(5)

    expect(applied).toEqual(["two.ssrg"])
  })
})

describe("hover", () => {
  test("maps editor hover positions and ranges across CRLF", () => {
    for (const prefix of [
      "// 1\r\n// 2\r\n// 3\r\n",
      "// 日本🌊\r\n\r\n// x\n",
    ]) {
      const before = `${prefix}let `
      const source = `${before}alpha = 1`
      const start = new TextEncoder().encode(before).length
      const from = before.replaceAll("\r\n", "\n").length
      const analysis: AnalysisDocument = {
        ...document(source),
        typeOccurrences: [{ range: { start, end: start + 5 }, type: "Int" }],
      }
      for (let position = from; position < from + 5; position++) {
        expect(analysisHoverAt(analysis, source, position)).toMatchObject({
          from,
          to: from + 5,
          type: "Int",
        })
      }
      expect(analysisHoverAt(analysis, source, from - 1)).toBeUndefined()
      expect(analysisHoverAt(analysis, source, from + 5)).toBeUndefined()
    }
  })

  test("shows an argument, not the call around it", () => {
    const source = "show n 1 + 2"
    const show = {
      identity: "std/prelude::show",
      name: "show",
      module: "std/prelude",
      typeParameters: [],
      parameters: [{ type: "A" }],
      result: "String",
      constraints: [],
      signature: "show arg1: A -> String",
      remainingParameters: [],
    }
    const symbol = {
      module: "main",
      namespace: "value",
      kind: "let",
      definition: { start: 0, end: 0 },
    }
    const analysis: AnalysisDocument = {
      ...document(source),
      symbols: [
        { ...symbol, id: 0, identity: show.identity, name: "show" },
        { ...symbol, id: 1, identity: "main::n", name: "n", typeName: "Int" },
        { ...symbol, id: 2, identity: "std/prelude::+", name: "+" },
      ],
      symbolOccurrences: [
        { range: { start: 0, end: 4 }, symbol: 0 },
        { range: { start: 5, end: 6 }, symbol: 1 },
        { range: { start: 9, end: 10 }, symbol: 2 },
      ],
      typeOccurrences: [
        { range: { start: 0, end: 12 }, type: "String" },
        { range: { start: 5, end: 6 }, type: "Int" },
        { range: { start: 7, end: 8 }, type: "Int" },
        { range: { start: 7, end: 12 }, type: "Int" },
      ],
      callableOccurrences: [{ range: { start: 0, end: 12 }, callable: show }],
    }
    const title = (position: number) =>
      analysisHoverAt(analysis, source, position)?.title
    expect(title(1)).toBe("show arg1: A -> String")
    expect(title(5)).toBe("n: Int")
    expect(title(7)).toBe("expression: Int")
    expect(title(9)).toBe("+: Int")
  })

  test("a module alias names its module, not the member after it", () => {
    const source = "arrays.length xs"
    const length = {
      identity: "std/array::length",
      name: "length",
      module: "std/array",
      typeParameters: ["A"],
      parameters: [{ type: "Array<A>" }],
      result: "Int",
      constraints: [],
      signature: "length arg1: Array<A> -> Int",
      remainingParameters: [],
    }
    const symbol = {
      module: "std/array",
      definition: { start: 0, end: 0 },
      kind: "import",
    }
    const analysis: AnalysisDocument = {
      ...document(source),
      symbols: [
        {
          ...symbol,
          id: 0,
          identity: "std/array::*",
          name: "arrays",
          namespace: "module",
        },
        {
          ...symbol,
          id: 1,
          identity: length.identity,
          name: "length",
          namespace: "value",
          callable: length,
        },
      ],
      symbolOccurrences: [
        { range: { start: 0, end: 13 }, symbol: 1 },
        { range: { start: 0, end: 6 }, symbol: 0 },
      ],
      typeOccurrences: [{ range: { start: 0, end: 13 }, type: "Int" }],
      callableOccurrences: [{ range: { start: 0, end: 16 }, callable: length }],
    }
    expect(analysisHoverAt(analysis, source, 2)).toEqual({
      from: 0,
      to: 6,
      title: "arrays",
      module: "std/array",
      constraints: [],
      remaining: [],
    })
    expect(analysisHoverAt(analysis, source, 8)?.title).toBe(length.signature)
  })
})
