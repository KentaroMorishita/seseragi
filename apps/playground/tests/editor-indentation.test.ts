import { describe, expect, test } from "bun:test"
import { insertNewlineAndIndent } from "@codemirror/commands"
import { indentRange } from "@codemirror/language"
import type { EditorState, Transaction } from "@codemirror/state"
import { createEditorState } from "../src/editor/create-editor"

/** `source` holds `▮` at the cursor. */
function edit(source: string): EditorState {
  const cursor = source.indexOf("▮")
  const state = createEditorState(source.replace("▮", ""), () => {})
  return state.update({ selection: { anchor: cursor } }).state
}

function enter(source: string): string {
  let state = edit(source)
  insertNewlineAndIndent({
    state,
    dispatch: (transaction: Transaction) => {
      state = transaction.state
    },
  })
  const text = state.doc.toString()
  const cursor = state.selection.main.head
  return `${text.slice(0, cursor)}▮${text.slice(cursor)}`
}

function reindent(source: string): string {
  const state = createEditorState(source, () => {})
  const changes = indentRange(state, 0, state.doc.length)
  return state.update({ changes }).state.doc.toString()
}

describe("automatic indentation", () => {
  test("goes one level deeper inside brackets", () => {
    for (const [before, after] of [
      ["do {▮}", "do {\n  ▮\n}"],
      ["  do {▮}", "  do {\n    ▮\n  }"],
      ["do {▮", "do {\n  ▮"],
      ["let xs = [▮]", "let xs = [\n  ▮\n]"],
      ["f (a,▮", "f (a,\n  ▮"],
      ["f ({▮})", "f ({\n  ▮\n})"],
      ["let r = {\n  a: 1,▮\n}", "let r = {\n  a: 1,\n  ▮\n}"],
    ] as const) {
      expect(enter(before)).toBe(after)
    }
  })

  test("goes one level deeper where the right side is still to come", () => {
    for (const line of [
      "fn f x: Int -> Int =",
      "type T =",
      "if a then",
      "else",
      "\\v ->",
      "let a = // why",
    ]) {
      expect(enter(`${line}▮`)).toBe(`${line}\n  ▮`)
    }
    expect(enter("match x {\n  A ->▮\n}")).toBe("match x {\n  A ->\n    ▮\n}")
  })

  test("keeps the level after a complete line", () => {
    for (const [before, after] of [
      ["let a = 1▮", "let a = 1\n▮"],
      ["a ==▮", "a ==\n▮"],
      ["fn f =\n  1▮", "fn f =\n  1\n  ▮"],
      ["fn f =\n  // why▮", "fn f =\n  // why\n  ▮"],
      ["f (\n  a,\n    b)▮", "f (\n  a,\n    b)\n▮"],
      ["let r = {\n  a: 1\n}▮", "let r = {\n  a: 1\n}\n▮"],
      ["  let r = { a: 1 }▮", "  let r = { a: 1 }\n  ▮"],
    ] as const) {
      expect(enter(before)).toBe(after)
    }
  })

  test("strings, comments and templates open nothing", () => {
    for (const [before, after] of [
      ['let s = "{ ="▮', 'let s = "{ ="\n▮'],
      ["let a = 1 // {▮", "let a = 1 // {\n▮"],
      ["let s = `{ (`▮", "let s = `{ (`\n▮"],
      ["let s = `a\n    b`▮", "let s = `a\n    b`\n▮"],
      ["let s = `a▮b`", "let s = `a\n▮b`"],
      ["let s = `${f {▮}}`", "let s = `${f {\n  ▮\n}}`"],
    ] as const) {
      expect(enter(before)).toBe(after)
    }
  })

  test("a closing bracket returns to the line that opened it", () => {
    const state = edit("  f {\n    a▮")
    const pattern = state.languageDataAt<RegExp>("indentOnInput", 4)[0]
    expect(pattern?.test("    }")).toBe(true)
    expect(reindent("  f {\n    a\n    }")).toBe("  f {\n    a\n  }")
    expect(reindent("f ({\n  a\n    })")).toBe("f ({\n  a\n})")
  })

  test("aligned continuations keep their place", () => {
    const source = "let r =\n  xs\n    |> f\n    |> g\n"
    expect(reindent(source)).toBe(source)
  })
})

test("a double click selects the ' of a name", () => {
  const state = edit("let account' = 1▮")
  const word = state.wordAt(5)
  expect(word && state.sliceDoc(word.from, word.to)).toBe("account'")
})
