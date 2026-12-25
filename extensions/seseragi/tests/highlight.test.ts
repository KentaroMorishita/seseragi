import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { createOnigScanner, createOnigString, loadWASM } from "vscode-oniguruma"
import { INITIAL, parseRawGrammar, Registry } from "vscode-textmate"

const EXTENSION = join(import.meta.dir, "..")
const ARTIFACTS = join(EXTENSION, "../../examples/spec/artifacts")
const GRAMMAR = join(EXTENSION, "syntaxes/seseragi.tmLanguage.json")

await loadWASM(
  await Bun.file(
    Bun.resolveSync("vscode-oniguruma/release/onig.wasm", EXTENSION)
  ).arrayBuffer()
)
const grammar = await new Registry({
  onigLib: Promise.resolve({ createOnigScanner, createOnigString }),
  loadGrammar: async () =>
    parseRawGrammar(readFileSync(GRAMMAR, "utf8"), GRAMMAR),
}).loadGrammar("source.seseragi")
if (grammar === null) throw new Error("the grammar does not load")

type Part = { start: number; text: string; scope: string }

/** The colored parts of `source`; `scope` joins every scope of the part. */
function highlight(source: string): Part[] {
  const parts: Part[] = []
  let stack = INITIAL
  let offset = 0
  for (const line of source.split("\n")) {
    const result = grammar.tokenizeLine(line, stack)
    for (const { startIndex, endIndex, scopes } of result.tokens) {
      const text = line.slice(startIndex, endIndex)
      if (text.trim() === "") continue
      parts.push({
        start: offset + startIndex,
        text,
        scope: scopes.slice(1).join(" "),
      })
    }
    stack = result.ruleStack
    offset += line.length + 1
  }
  return parts
}

function scopeOf(source: string, text: string): string {
  const part = highlight(source).find((candidate) => candidate.text === text)
  if (part === undefined) throw new Error(`${text} is not one token: ${source}`)
  return part.scope
}

const EXPECTED: [RegExp, RegExp][] = [
  [/^trivia\.comment/, /comment/],
  [/^literal\.(string|char)/, /string\.quoted/],
  [/^literal\.(integer|float)/, /constant\.numeric|invalid\.illegal\.numeric/],
  [/^literal\.boolean/, /constant\.language\.boolean/],
  [/^keyword/, /keyword\.control/],
  [/^identifier\.upper/, /entity\.name\.type/],
  [
    /^identifier\.lower/,
    /variable|entity\.name\.function|support\.function|keyword\.control|storage\.modifier/,
  ],
  [
    /^operator/,
    /keyword\.operator|punctuation\.(accessor|separator\.variant|definition\.optional-field)/,
  ],
  [/^wildcard/, /constant\.language\.wildcard/],
]

test("colors every token of the lexer as one token of its kind", () => {
  const wrong: string[] = []
  let compared = 0
  for (const path of new Bun.Glob("**/tokens.json").scanSync(ARTIFACTS)) {
    const { source, tokens } = JSON.parse(
      readFileSync(join(ARTIFACTS, path), "utf8")
    ) as {
      source: string
      tokens: { kind: string; start: number; end: number; raw: string }[]
    }
    const text = readFileSync(join(ARTIFACTS, dirname(path), source), "utf8")
    // Token offsets count UTF-8 bytes; the parts count UTF-16 units.
    const bytes = Buffer.from(text)
    const parts = highlight(text)
    for (const token of tokens) {
      const expected = EXPECTED.find(([kind]) => kind.test(token.kind))?.[1]
      if (expected === undefined) continue
      const start = bytes.subarray(0, token.start).toString().length
      const end = start + token.raw.length
      const inside = parts.filter(
        (part) => part.start < end && part.start + part.text.length > start
      )
      const whole =
        /^(trivia|literal\.(string|char))/.test(token.kind) ||
        inside.length === 1
      compared += 1
      if (!whole || !inside.every((part) => expected.test(part.scope))) {
        wrong.push(`${path}: ${token.kind} ${token.raw}`)
      }
    }
  }
  expect(compared).toBeGreaterThan(1000)
  expect(wrong).toEqual([])
})

test("a literal that is never closed ends with its line", () => {
  for (const open of ['"open', "'x", '"open\\']) {
    expect(scopeOf(`let a = ${open}\nlet b = 1`, "b")).toStartWith("variable")
  }
})

test("a custom operator is one token", () => {
  for (const operator of [
    "<+>",
    "<=>",
    "::",
    "++",
    "|>>",
    ">+>",
    "~>",
    "?:>",
  ]) {
    expect(scopeOf(`a ${operator} b`, operator)).toContain("operator.custom")
  }
  expect(scopeOf("a >>= b", ">>=")).toContain("operator.bind")
  expect(scopeOf("a =// c", "=")).toContain("operator.assignment")
})

test("each > that closes type arguments is one token", () => {
  const parts = highlight("fn f x: Array<Maybe<Int>>->Int = x")
  expect(parts.filter(({ text }) => text === ">")).toHaveLength(2)
  expect(parts.some(({ text }) => text === "->")).toBe(true)
})

test("an interpolation ends at its own brace", () => {
  const source = '`${f { x: { y: 1 } } "a"} b`'
  expect(scopeOf(source, "a")).toContain("string.quoted.double")
  expect(scopeOf(source, " b")).toBe("string.template.seseragi")
})

test("names follow the identifiers of the language", () => {
  for (const name of ["値", "_hidden", "account'", "if'", "名前'"]) {
    expect(scopeOf(`let x = ${name}`, name)).toStartWith("variable")
  }
  expect(scopeOf("fn 計算 a: Int", "計算")).toContain("function.definition")
})

test("a declaration word can name a field", () => {
  for (const source of ["x.type", "{ type: 1 }", "{ type?: Int }"]) {
    expect(scopeOf(source, "type")).toStartWith("variable")
  }
  expect(scopeOf("1..if", "if")).toStartWith("keyword")
})

test("a misspelled number is one invalid token", () => {
  for (const number of ["01", "1._0", "1.", "1e+", "0b12", "1.0_"]) {
    expect(scopeOf(`let x = ${number}`, number)).toStartWith("invalid")
  }
})

test("a number with a base prefix has no exponent", () => {
  for (const number of ["0xFe", "0b1e", "0o7E"]) {
    for (const sign of ["+", "-"]) {
      expect(scopeOf(`let x = ${number}${sign}a`, number)).toContain("numeric")
    }
  }
})

test("a double click selects a whole name", () => {
  const { wordPattern } = JSON.parse(
    readFileSync(join(EXTENSION, "language-configuration.json"), "utf8")
  )
  const words = new RegExp(wordPattern.pattern, `${wordPattern.flags}g`)
  expect("let 次の値 = account' + _a - 1.5".match(words)).toEqual([
    "let",
    "次の値",
    "account'",
    "_a",
    "1.5",
  ])
})

test("a backtick stays alone, since it also starts a list", () => {
  const { autoClosingPairs } = JSON.parse(
    readFileSync(join(EXTENSION, "language-configuration.json"), "utf8")
  )
  expect(JSON.stringify(autoClosingPairs)).not.toContain("`")
})
