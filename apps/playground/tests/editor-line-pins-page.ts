import { createEditor, setEditorLinePins } from "../src/editor/create-editor"

// The page of editor-line-pins-browser.test.ts: the Tour's editor with a pin on
// the first line, and text around it that a "Select All" must leave alone.
document.body.append("before the editor")
const parent = document.createElement("div")
parent.className = "tour-code-card"
document.body.append(parent)
const editor = createEditor(parent, "one\ntwo\nthree", () => undefined)
document.body.append("after the editor")
setEditorLinePins(editor, [
  { line: 1, label: "1" },
  { line: 3, label: "2" },
])
Object.assign(window, {
  source: () => editor.state.doc.toString(),
  replace: (from: number, to: number, insert: string) =>
    editor.dispatch({ changes: { from, to, insert } }),
})
