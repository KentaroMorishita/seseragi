import { lintGutter } from "@codemirror/lint"
import {
  type ChangeDesc,
  Compartment,
  EditorState,
  MapMode,
  StateField,
  type Text,
} from "@codemirror/state"
import {
  activateHover,
  Decoration,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  highlightTrailingWhitespace,
  hoverTooltip,
  lineNumbers,
  repositionTooltips,
  showTooltip,
  type Tooltip,
  tooltips,
  ViewPlugin,
} from "@codemirror/view"
import type { EditorHover } from "../analysis/hover"
import { editingExtensions } from "./editing-extensions"
import { indentationWhitespaceField } from "./indent-whitespace"
import { highlightSeseragi, seseragiLanguage } from "./seseragi-language"
import { seseragiEditorTheme } from "./theme"

const whitespaceCompartment = new Compartment()
const editableCompartment = new Compartment()
const linePinsCompartment = new Compartment()
const coachMarkCompartment = new Compartment()

export function createEditor(
  parent: HTMLElement,
  source: string,
  onChange: (source: string) => void,
  hoverAt?: (position: number) => EditorHover | undefined
): EditorView {
  return new EditorView({
    parent,
    state: createEditorState(source, onChange, hoverAt),
  })
}

export function createEditorState(
  source: string,
  onChange: (source: string) => void,
  hoverAt?: (position: number) => EditorHover | undefined
): EditorState {
  return EditorState.create({
    doc: source,
    extensions: [
      lineNumbers(),
      highlightSpecialChars(),
      editingExtensions,
      highlightActiveLine(),
      highlightActiveLineGutter(),
      lintGutter(),
      whitespaceCompartment.of([]),
      editableCompartment.of(EditorView.editable.of(true)),
      linePinsCompartment.of([]),
      coachMarkCompartment.of([]),
      ...(hoverAt === undefined ? [] : analysisTooltipExtensions(hoverAt)),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({
        "aria-label": "Seseragi source editor",
        "aria-keyshortcuts":
          "F6 Shift+F6 Control+Shift+E Meta+Shift+E Control+F Meta+F Control+H Meta+H Control+/ Meta+/ Alt+ArrowUp Alt+ArrowDown",
      }),
      seseragiLanguage,
      ...seseragiEditorTheme,
      EditorView.updateListener.of((update) => {
        if (update.docChanged) onChange(update.state.doc.toString())
      }),
    ],
  })
}

export function editorWhitespaceExtensions(visible: boolean) {
  return visible
    ? [indentationWhitespaceField, highlightTrailingWhitespace()]
    : []
}

export function setEditorWhitespaceVisible(
  editor: EditorView,
  visible: boolean
): void {
  editor.dispatch({
    effects: whitespaceCompartment.reconfigure(
      editorWhitespaceExtensions(visible)
    ),
  })
}

export function setEditorEditable(editor: EditorView, editable: boolean): void {
  editor.dispatch({
    effects: editableCompartment.reconfigure(EditorView.editable.of(editable)),
  })
  editor.contentDOM.setAttribute("aria-disabled", String(!editable))
}

function analysisTooltipExtensions(
  hoverAt: (position: number) => EditorHover | undefined
) {
  const tooltip = analysisHoverTooltip(hoverAt)
  return [
    tooltip,
    tooltips({
      parent: document.body,
      tooltipSpace: () => visualViewportSpace(document),
    }),
    EditorView.domEventHandlers({
      pointerup(event, view) {
        if (event.pointerType !== "touch") return false
        activateHover(view, view.state.selection.main.head, 1, {
          tooltip,
          until: (transaction) =>
            transaction.docChanged || transaction.selection !== undefined,
        })
        return false
      },
    }),
    ViewPlugin.fromClass(
      class {
        readonly viewport = window.visualViewport
        readonly reposition = (): void => repositionTooltips(this.view)

        constructor(readonly view: EditorView) {
          this.viewport?.addEventListener("resize", this.reposition)
          this.viewport?.addEventListener("scroll", this.reposition)
        }

        destroy(): void {
          this.viewport?.removeEventListener("resize", this.reposition)
          this.viewport?.removeEventListener("scroll", this.reposition)
        }
      }
    ),
  ]
}

export function visualViewportSpace(ownerDocument: Document): {
  readonly left: number
  readonly right: number
  readonly top: number
  readonly bottom: number
} {
  const viewport = ownerDocument.defaultView?.visualViewport
  const margin = 8
  const left = (viewport?.offsetLeft ?? 0) + margin
  const top = (viewport?.offsetTop ?? 0) + margin
  const width = viewport?.width ?? ownerDocument.documentElement.clientWidth
  const height = viewport?.height ?? ownerDocument.documentElement.clientHeight
  return {
    left,
    right: left + Math.max(0, width - margin * 2),
    top,
    bottom: top + Math.max(0, height - margin * 2),
  }
}

function analysisHoverTooltip(
  hoverAt: (position: number) => EditorHover | undefined
) {
  return hoverTooltip((_view, position) => {
    const hover = hoverAt(position)
    if (hover === undefined) return null
    return {
      pos: hover.from,
      end: hover.to,
      above: true,
      create: () => {
        const dom = document.createElement("div")
        dom.className = "analysis-hover"
        const signature = document.createElement("code")
        signature.className = "analysis-hover-signature"
        signature.append(
          ...highlightSeseragi(hover.title).map(({ text, classes }) => {
            const span = document.createElement("span")
            span.textContent = text
            if (classes) span.className = classes
            return span
          })
        )
        dom.append(signature)
        if (hover.type !== undefined && !hover.title.endsWith(hover.type)) {
          const type = document.createElement("span")
          type.className = "analysis-hover-detail"
          type.textContent = `Inferred: ${hover.type}`
          dom.append(type)
        }
        if (hover.remaining.length > 0) {
          const remaining = document.createElement("span")
          remaining.className = "analysis-hover-detail"
          remaining.textContent = `Remaining: ${hover.remaining.join(" → ")}`
          dom.append(remaining)
        }
        if (hover.constraints.length > 0) {
          const constraints = document.createElement("span")
          constraints.className = "analysis-hover-detail"
          constraints.textContent = `where ${hover.constraints.join(", ")}`
          dom.append(constraints)
        }
        if (hover.module !== undefined) {
          const module = document.createElement("small")
          module.textContent = hover.module
          dom.append(module)
        }
        if (hover.description !== undefined) {
          const description = document.createElement("p")
          description.textContent = hover.description
          dom.append(description)
        }
        return { dom }
      },
    }
  })
}

export function replaceEditorSource(editor: EditorView, source: string): void {
  editor.dispatch({
    changes: { from: 0, to: editor.state.doc.length, insert: source },
  })
}

export type EditorLinePin = Readonly<{ line: number; label: string }>
type PlacedLinePin = Readonly<{ at: number; label: string }>

// Decoration.line は、直前の改行が消えると自分も消える。前の行を消しても印が残るように、
// 位置は自分で移す。行ごと消えた印は外す。
function moveLinePins(
  pins: readonly PlacedLinePin[],
  changes: ChangeDesc,
  doc: Text
): readonly PlacedLinePin[] {
  const moved = pins.flatMap(({ at, label }) => {
    // 前に行が入ったら、元の行と一緒に動く。行の頭に文字が入ったら、動かない。
    const after = changes.mapPos(at, 1, MapMode.TrackDel)
    if (after === null) return []
    const stays = doc.lineAt(after).from !== after
    return [{ at: stays ? changes.mapPos(at, -1) : after, label }]
  })
  // 先頭の行を消すと、次の印が同じ位置に来る。残った行の印は後ろのほう。
  return moved.filter((pin, index) => pin.at !== moved[index + 1]?.at)
}

// Tour の Walkthrough の番号（①②）を、エディターの該当する行の先頭にピンとして出す。
// 書き換えでコードがずれても、ピンは同じ行に付いていく。
// 番号は行の属性に入れて CSS で描く。エディターの文字（コピーや読み上げ）に混ざらない。
// 本文に要素を入れると、先頭にあるとき WebKit の「すべて選択」がページ全体を選ぶ。
export function setEditorLinePins(
  editor: EditorView,
  pins: readonly EditorLinePin[]
): void {
  const field = StateField.define<readonly PlacedLinePin[]>({
    create: (state) =>
      pins
        .filter(({ line }) => line >= 1 && line <= state.doc.lines)
        .map(({ line, label }) => ({ at: state.doc.line(line).from, label })),
    update: (placed, { changes, docChanged, newDoc }) =>
      docChanged ? moveLinePins(placed, changes, newDoc) : placed,
    provide: (field) =>
      EditorView.decorations.compute([field, "doc"], (state) =>
        Decoration.set(
          state
            .field(field)
            .filter(({ at }) => state.doc.lineAt(at).from === at)
            .map(({ at, label }) =>
              Decoration.line({
                class: "cm-line-pin",
                attributes: { "data-label": label },
              }).range(at)
            ),
          true
        )
      ),
  })
  editor.dispatch({
    effects: linePinsCompartment.reconfigure(pins.length === 0 ? [] : field),
  })
}

export type EditorCoachMark = Readonly<{
  from: number
  to: number
  render: () => HTMLElement
}>

// 初めて開いた最初の例で、書き換える場所を指すひとこと（コーチマーク）。
// 指す文字に印を付け、その下に吹き出しを出す。コードを書き換えても、同じ文字に付いていく。
export function setEditorCoachMark(
  editor: EditorView,
  mark: EditorCoachMark | undefined
): void {
  if (mark === undefined) {
    editor.dispatch({ effects: coachMarkCompartment.reconfigure([]) })
    return
  }
  const highlight = Decoration.mark({ class: "cm-coach-anchor" })
  const field = StateField.define<{ from: number; to: number }>({
    create: () => ({ from: mark.from, to: mark.to }),
    update: (range, transaction) => ({
      from: transaction.changes.mapPos(range.from, 1),
      to: transaction.changes.mapPos(range.to, -1),
    }),
    provide: (value) => [
      showTooltip.compute([value], (state): Tooltip | null => {
        const range = state.field(value)
        return {
          pos: range.from,
          above: false,
          // エディターは返した要素に自分の吹き出しの見た目を付けるので、
          // ひとことのカードは一段内側に置く
          create: (view) => {
            const dom = view.dom.ownerDocument.createElement("div")
            dom.className = "cm-coach-tooltip"
            dom.append(mark.render())
            return { dom }
          },
        }
      }),
      EditorView.decorations.compute([value], (state) => {
        const range = state.field(value)
        return range.to > range.from
          ? Decoration.set([highlight.range(range.from, range.to)])
          : Decoration.none
      }),
    ],
  })
  editor.dispatch({ effects: coachMarkCompartment.reconfigure(field) })
}
