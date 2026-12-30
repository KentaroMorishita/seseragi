import { expect, test } from "bun:test"
import { EditorState } from "@codemirror/state"
import { toEditorDiagnostics } from "../src/diagnostics/editor-diagnostics"
import {
  utf8RangeToEditorRange,
  utf8RangeToSourceLocation,
} from "../src/diagnostics/source-range"

function checkRange(
  source: string,
  start: number,
  end: number,
  expected: string
) {
  const primary = { start, end }
  const { from, to } = utf8RangeToEditorRange(source, primary)
  const state = EditorState.create({
    doc: source,
    selection: { anchor: from, head: to },
  })
  expect(state.sliceDoc(from, to)).toBe(expected)
  const [marker] = toEditorDiagnostics(source, [
    {
      primary,
      code: "test",
      message: "",
      messageKey: "",
      expectedType: null,
      actualType: null,
      related: [],
      labels: [],
      notes: [],
      helps: [],
      fixes: [],
    },
  ])
  expect(marker).toMatchObject({ from, to })
  return { from, to }
}

for (const nl of ["\n", "\r\n"]) {
  test(`diagnostic selection and markers after ${JSON.stringify(nl)}`, () => {
    const prefix = `// あ${nl}let a = "`
    const source = `${prefix}🦀" + missing${nl}`
    const start = new TextEncoder().encode(prefix).length
    checkRange(source, start, start + 4, "🦀")
    checkRange(source, start + 8, start + 15, "missing")
    expect(
      utf8RangeToSourceLocation(source, { start, end: start + 4 }).start
    ).toEqual({ line: 2, column: 10 })
  })
}

test("mixed line endings inside a diagnostic and empty ranges", () => {
  const source = "🦀\r\na\r\n🦀\r\nb\n"
  expect(checkRange(source, 6, 15, "a\n🦀\n")).toEqual({ from: 3, to: 8 })
  expect(checkRange(source, 9, 9, "")).toEqual({ from: 5, to: 5 })
  expect(checkRange(source, 17, 17, "")).toEqual({ from: 10, to: 10 })
})
