import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { toggleBlockComment, toggleComment } from "@codemirror/commands"
import { EditorState, type StateCommand } from "@codemirror/state"
import {
  classifyIdentifier,
  highlightSeseragi,
  seseragiLanguage,
} from "../src/editor/seseragi-language"

function highlightedTokens(source: string) {
  return highlightSeseragi(source).filter(({ classes }) => classes !== "")
}

function runCommand(
  source: string,
  command: StateCommand,
  selection = { anchor: 0, head: 0 }
): string {
  let state = EditorState.create({
    doc: source,
    selection,
    extensions: [seseragiLanguage],
  })
  const handled = command({
    state,
    dispatch: (transaction) => {
      state = transaction.state
    },
  })
  expect(handled).toBe(true)
  return state.doc.toString()
}

describe("Seseragi syntax classification", () => {
  test("classifies language declarations and Effect keywords", () => {
    for (const keyword of [
      "pub",
      "type",
      "fn",
      "effect",
      "do",
      "with",
      "fails",
    ]) {
      expect(classifyIdentifier(keyword)).toBe("keyword")
    }
  })

  test("distinguishes constructors, builtins, booleans, and values", () => {
    expect(classifyIdentifier("Effect")).toBe("builtin-type")
    expect(classifyIdentifier("Player1Wins")).toBe("type-name")
    expect(classifyIdentifier("True")).toBe("bool")
    expect(classifyIdentifier("decide")).toBe("variable")
  })

  test("reuses Seseragi classification for analysis signatures", () => {
    expect(highlightSeseragi("map: (A -> B) -> Array<A> -> Array<B>")).toEqual(
      expect.arrayContaining([
        { text: "map", classes: "tok-variableName" },
        { text: "->", classes: "tok-operator" },
        { text: "Array", classes: "tok-standardType" },
      ])
    )
  })

  test("keeps every Tour operator in the shared highlighted token stream", () => {
    const operators = highlightSeseragi(
      "mapped <$> value <*> argument >>= next\nstate := *current"
    ).filter(({ text }) => ["<$>", "<*>", ">>=", ":=", "*"].includes(text))

    expect(operators).toEqual([
      { text: "<$>", classes: "tok-operator" },
      { text: "<*>", classes: "tok-operator" },
      { text: ">>=", classes: "tok-operator" },
      { text: ":=", classes: "tok-operator" },
      { text: "*", classes: "tok-operator" },
    ])
  })

  test("highlights List literals without swallowing them as templates", () => {
    expect(highlightedTokens("`[1, value + 2]")).toEqual([
      { text: "`[", classes: "tok-punctuation" },
      { text: "1", classes: "tok-number" },
      { text: ",", classes: "tok-punctuation" },
      { text: "value", classes: "tok-variableName" },
      { text: "+", classes: "tok-operator" },
      { text: "2", classes: "tok-number" },
      { text: "]", classes: "tok-punctuation" },
    ])
  })

  test("highlights record spread as one operator token", () => {
    expect(highlightedTokens("{ ...base, name: value }")).toContainEqual({
      text: "...",
      classes: "tok-operator",
    })
  })

  test("highlights template interpolation as Seseragi expressions", () => {
    expect(highlightedTokens("`hello ${name'}: ${Badge}`")).toEqual([
      { text: "`hello ", classes: "tok-string" },
      { text: "${", classes: "tok-punctuation" },
      { text: "name'", classes: "tok-variableName" },
      { text: "}", classes: "tok-punctuation" },
      { text: ": ", classes: "tok-string" },
      { text: "${", classes: "tok-punctuation" },
      { text: "Badge", classes: "tok-typeName" },
      { text: "}", classes: "tok-punctuation" },
      { text: "`", classes: "tok-string" },
    ])
  })

  test("keeps escaped markers as text and tracks nested interpolation", () => {
    expect(highlightedTokens("`literal \\${name}`")).toEqual([
      { text: "`literal \\${name}`", classes: "tok-string" },
    ])

    const nested = highlightedTokens("`outer ${render `inner ${name}`}`")
    expect(
      nested.filter(({ text }) => text === "render" || text === "name")
    ).toEqual([
      { text: "render", classes: "tok-variableName" },
      { text: "name", classes: "tok-variableName" },
    ])
  })

  test("toggles line comments through the CodeMirror comment command", () => {
    const source = "let answer = 42\nprintln answer"
    const commented = runCommand(source, toggleComment, {
      anchor: 0,
      head: source.length,
    })

    expect(commented).toBe("// let answer = 42\n// println answer")
    expect(
      runCommand(commented, toggleComment, {
        anchor: 0,
        head: commented.length,
      })
    ).toBe(source)
  })

  test("the block comment command leaves the source alone", () => {
    const state = EditorState.create({
      doc: "value + 1",
      selection: { anchor: 0, head: 9 },
      extensions: [seseragiLanguage],
    })
    expect(toggleBlockComment({ state, dispatch: () => {} })).toBe(false)
  })

  test("does not read /* as a comment", () => {
    expect(highlightedTokens("a /* b").at(-1)).toEqual({
      text: "b",
      classes: "tok-variableName",
    })
  })

  test("classifies every declaration word", () => {
    for (const word of [
      "alias",
      "struct",
      "newtype",
      "opaque",
      "operator",
      "infix",
      "infixl",
      "infixr",
      "rec",
      "deprecated",
    ]) {
      expect(classifyIdentifier(word)).toBe("keyword")
    }
    expect(highlightedTokens("task fn")[0]?.classes).toBe("tok-keyword")
    expect(highlightedTokens("task + 1")[0]?.classes).toBe("tok-variableName")
  })

  test("a declaration word can name a field", () => {
    for (const source of ["x.type", "{ type: 1 }", "{ type?: Int }"]) {
      expect(highlightedTokens(source)).toContainEqual({
        text: "type",
        classes: "tok-variableName",
      })
    }
    expect(highlightedTokens("1..if")).toContainEqual({
      text: "if",
      classes: "tok-keyword",
    })
  })

  test("reads a number to its end", () => {
    for (const number of ["0x1F", "1e1_0", "1.5e-3", "1._0", "01", "1e+"]) {
      expect(highlightedTokens(number)).toEqual([
        { text: number, classes: "tok-number" },
      ])
    }
    // A number with a base prefix has no exponent.
    for (const number of ["0xFe", "0XFE", "0b1e", "0o7e"]) {
      expect(highlightedTokens(`${number}-a`).map(({ text }) => text)).toEqual([
        number,
        "-",
        "a",
      ])
    }
    expect(highlightedTokens("1..3").map(({ text }) => text)).toEqual([
      "1",
      "..",
      "3",
    ])
  })
})

const ARTIFACTS = join(import.meta.dir, "../../../examples/spec/artifacts")

test("no highlighted token splits a token of the lexer", () => {
  const split: string[] = []
  let compared = 0
  for (const path of new Bun.Glob("**/tokens.json").scanSync(ARTIFACTS)) {
    const { source, tokens } = JSON.parse(
      readFileSync(join(ARTIFACTS, path), "utf8")
    ) as {
      source: string
      tokens: { kind: string; start: number; end: number; raw: string }[]
    }
    const text = readFileSync(join(ARTIFACTS, dirname(path), source), "utf8")
    // Token offsets count UTF-8 bytes.
    const bytes = Buffer.from(text)
    const boundaries = new Set<number>()
    let offset = 0
    for (const part of highlightSeseragi(text)) {
      boundaries.add(offset)
      offset += Buffer.byteLength(part.text)
    }
    expect(offset).toBe(bytes.length)
    for (const token of tokens) {
      if (token.kind.startsWith("trivia") || token.kind === "literal.template")
        continue
      compared += 1
      for (let at = token.start + 1; at < token.end; at += 1) {
        if (boundaries.has(at)) split.push(`${path}: ${token.raw}`)
      }
    }
  }
  expect(compared).toBeGreaterThan(1000)
  expect(split).toEqual([])
})

test("highlights Char literals without consuming identifier apostrophes", () => {
  const tokens = highlightedTokens(
    "let account' = '瀬'\nlet result = classify '\\u{03BB}'"
  )
  expect(tokens).toEqual(
    expect.arrayContaining([
      { text: "account'", classes: "tok-variableName" },
      { text: "'瀬'", classes: "tok-string" },
      { text: "'\\u{03BB}'", classes: "tok-string" },
    ])
  )
})
