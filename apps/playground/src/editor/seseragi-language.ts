import {
  type IndentContext,
  StreamLanguage,
  type StreamParser,
  type StringStream,
} from "@codemirror/language"
import { highlightCode, tagHighlighter, tags } from "@lezer/highlight"

const RESERVED_WORDS = new Set([
  "do",
  "effect",
  "else",
  "fails",
  "fn",
  "for",
  "if",
  "let",
  "match",
  "pub",
  "rec",
  "then",
  "when",
  "with",
])

// Declaration words that can also name a record or struct field.
const DECLARATION_WORDS = new Set([
  "alias",
  "as",
  "deprecated",
  "deriving",
  "foreign",
  "from",
  "impl",
  "import",
  "infix",
  "infixl",
  "infixr",
  "instance",
  "newtype",
  "opaque",
  "operator",
  "struct",
  "trait",
  "type",
  "where",
])

// The spellings of 1.1 and 1.2 of the language specification, as the lexer
// reads them. A misspelled number is one token too, up to its end.
const IDENTIFIER = /^[\p{XID_Start}_][\p{XID_Continue}']*/u
const NUMBER =
  /^(?:\d\p{XID_Continue}*(?:\.(?:_*\d|(?![.\p{XID_Start}_]))\p{XID_Continue}*)?|\.\d\p{XID_Continue}*)/u
// Every `>` that closes type arguments is a token of its own. Any other run of
// symbols is one operator, and `//` in it starts a comment.
const OPERATOR =
  /^(?:\.\.\.|\.\.=|\.\.|\.|\\|>(?=>*(?:->|[&|]|\?:|:)?(?![!$%&*+\-./:<=>?@^|~]))|(?:(?!\/\/)[!$%&*+\-./:<=>?@^|~])+)/u
const FIELD_LABEL = /^\s*\??:(?![!$%&*+\-./:<=>?@^|~])/u

const BUILTIN_TYPES = new Set([
  "Array",
  "BigInt",
  "Bool",
  "Char",
  "Effect",
  "Either",
  "Float",
  "Int",
  "List",
  "Map",
  "Maybe",
  "Never",
  "Range",
  "Set",
  "String",
  "Unit",
])

const BOOLEAN_VALUES = new Set(["False", "True"])

export function classifyIdentifier(identifier: string): string | null {
  if (RESERVED_WORDS.has(identifier) || DECLARATION_WORDS.has(identifier)) {
    return "keyword"
  }
  if (BOOLEAN_VALUES.has(identifier)) return "bool"
  if (BUILTIN_TYPES.has(identifier)) return "builtin-type"
  if (/^\p{Uppercase}/u.test(identifier)) return "type-name"
  return "variable"
}

function isFieldName(stream: StringStream): boolean {
  const before = stream.string.slice(0, stream.start)
  return (
    /(?:^|[^.])\.$/u.test(before) || stream.match(FIELD_LABEL, false) !== null
  )
}

type State = {
  // Each active template stores 0 while scanning text and the nested brace
  // depth while scanning one of its interpolation expressions. A stack keeps
  // nested templates inside `${...}` structurally highlighted as well.
  templateInterpolationDepths: number[]
  layout: Layout
}

function scanTemplateText(stream: StringStream, state: State) {
  let escaped = false

  while (!stream.eol()) {
    if (!escaped && stream.match("${", false)) break

    const character = stream.next()
    if (escaped) {
      escaped = false
      continue
    }
    if (character === "\\") {
      escaped = true
      continue
    }
    if (character === "`") {
      state.templateInterpolationDepths.pop()
      break
    }
  }

  return "string"
}

/** Where the brackets and the last word of the lines read so far leave off. */
type Layout = {
  /** Counts the lines that hold a token. */
  line: number
  /** The column that the current line, or the bracket it closed, starts at. */
  indent: number
  started: boolean
  /** The line ends with a token whose right side goes one level deeper. */
  continues: boolean
  open: { readonly line: number; readonly indent: number }[]
}

function followLayout(
  layout: Layout,
  stream: StringStream,
  style: string | null
): void {
  const text = stream.current()
  if (text.trim() === "") return
  const isComment = style === "comment"
  if (!layout.started) {
    layout.started = true
    layout.line += 1
    layout.indent = stream.indentation()
  } else if (isComment) {
    return
  }
  layout.continues =
    (style === "operator" && (text === "=" || text === "->")) ||
    (style === "keyword" && (text === "then" || text === "else"))
  if (style !== "punctuation") return
  if (/[([{]$/u.test(text)) {
    layout.open.push({ line: layout.line, indent: layout.indent })
  } else if (/^[)\]}]$/u.test(text)) {
    layout.indent = layout.open.pop()?.indent ?? layout.indent
  }
}

/**
 * The column of the line after `state`, as the formatter nests it. Existing
 * lines only move when they start with a closing bracket, so that aligned
 * continuations such as `|> f` keep their place.
 */
function indentation(
  state: State,
  textAfter: string,
  context: IndentContext
): number | null {
  // Spaces in the text of a template belong to the string.
  if (state.templateInterpolationDepths.at(-1) === 0) return null
  const { layout } = state
  const innermost = layout.open.at(-1)
  if (/^[)\]}]/u.test(textAfter)) return innermost?.indent ?? null
  if (context.simulatedBreak === null) return null
  if (innermost !== undefined && innermost.line === layout.line) {
    return innermost.indent + context.unit
  }
  return layout.continues ? layout.indent + context.unit : layout.indent
}

function readToken(stream: StringStream, state: State): string | null {
  const templateDepth = state.templateInterpolationDepths.at(-1)
  if (templateDepth === 0) {
    if (stream.match("${")) {
      state.templateInterpolationDepths[
        state.templateInterpolationDepths.length - 1
      ] = 1
      return "punctuation"
    }
    return scanTemplateText(stream, state)
  }

  if (stream.eatSpace()) return null
  if (stream.match("//")) {
    stream.skipToEnd()
    return "comment"
  }
  // A backtick directly before `[` selects Seseragi's persistent List
  // literal/comprehension syntax. Consume only the sigil here so the
  // collection contents keep their normal number, name, and operator tags.
  if (stream.match(/^`(?=\[)/u)) return "punctuation"
  if (stream.match("`")) {
    state.templateInterpolationDepths.push(0)
    return scanTemplateText(stream, state)
  }
  if (stream.match(/^"(?:[^"\\]|\\.?)*"?/u)) return "string"
  if (stream.match(/^'(?:[^'\\]|\\.?)*'?/u)) return "string"
  const interpolationDepth = state.templateInterpolationDepths.at(-1)
  if (interpolationDepth !== undefined && interpolationDepth > 0) {
    const activeTemplate = state.templateInterpolationDepths.length - 1
    if (stream.match("{")) {
      state.templateInterpolationDepths[activeTemplate] = interpolationDepth + 1
      return "punctuation"
    }
    if (stream.match("}")) {
      state.templateInterpolationDepths[activeTemplate] = interpolationDepth - 1
      return "punctuation"
    }
  }
  if (stream.match(NUMBER)) {
    // Only a decimal number has an exponent; `0xFe-a` subtracts.
    if (/^(?!0[box]).*e$/iu.test(stream.current()))
      stream.match(/^[+-]\p{XID_Continue}*/u)
    return "number"
  }
  if (stream.match(OPERATOR)) return "operator"
  const identifier = stream.match(IDENTIFIER)
  if (Array.isArray(identifier)) {
    const name = identifier[0] ?? ""
    if (DECLARATION_WORDS.has(name) && isFieldName(stream)) return "variable"
    // `task` and `pure` are words only in front of a foreign function.
    if (
      /^(?:pure|task)$/u.test(name) &&
      stream.match(
        /^\s+(?:(?:constructor|method|property)\s+)?fn(?![\p{XID_Continue}'])/u,
        false
      )
    ) {
      return "keyword"
    }
    return classifyIdentifier(name)
  }
  if (stream.match(/^[()[\]{},;]/u)) return "punctuation"

  stream.next()
  return null
}

const parser: StreamParser<State> = {
  languageData: {
    indentOnInput: /^\s*[)\]}]$/u,
    wordChars: "'",
    commentTokens: {
      line: "//",
    },
  },
  tokenTable: {
    keyword: tags.keyword,
    bool: tags.bool,
    "builtin-type": tags.standard(tags.typeName),
    "type-name": tags.typeName,
    variable: tags.variableName,
    number: tags.number,
    string: tags.string,
    comment: tags.comment,
    operator: tags.operatorKeyword,
    punctuation: tags.punctuation,
  },
  startState: () => ({
    templateInterpolationDepths: [],
    layout: { line: 0, indent: 0, started: false, continues: false, open: [] },
  }),
  copyState: (state) => ({
    templateInterpolationDepths: [...state.templateInterpolationDepths],
    layout: { ...state.layout, open: [...state.layout.open] },
  }),
  indent: indentation,
  token(stream, state) {
    // A line that starts in the text of a template belongs to the line above.
    if (stream.sol())
      state.layout.started = state.templateInterpolationDepths.at(-1) === 0
    const style = readToken(stream, state)
    followLayout(state.layout, stream, style)
    return style
  },
}

export const seseragiLanguage = StreamLanguage.define(parser)

const seseragiClassHighlighter = tagHighlighter([
  { tag: tags.standard(tags.typeName), class: "tok-standardType" },
  { tag: tags.operatorKeyword, class: "tok-operator" },
  { tag: tags.keyword, class: "tok-keyword" },
  { tag: tags.typeName, class: "tok-typeName" },
  { tag: tags.variableName, class: "tok-variableName" },
  { tag: tags.bool, class: "tok-bool" },
  { tag: tags.number, class: "tok-number" },
  { tag: tags.string, class: "tok-string" },
  { tag: tags.comment, class: "tok-comment" },
  { tag: tags.punctuation, class: "tok-punctuation" },
])

export type HighlightedSeseragiPart = {
  readonly text: string
  readonly classes: string
}

export function highlightSeseragi(source: string): HighlightedSeseragiPart[] {
  const parts: HighlightedSeseragiPart[] = []
  highlightCode(
    source,
    seseragiLanguage.parser.parse(source),
    seseragiClassHighlighter,
    (text, classes) => parts.push({ text, classes }),
    () => parts.push({ text: "\n", classes: "" })
  )
  return parts
}
