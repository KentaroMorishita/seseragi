import { expect, test } from "bun:test"
import { join } from "node:path"

const configuration = await Bun.file(
  join(import.meta.dir, "../language-configuration.json")
).json()
const opens = new RegExp(configuration.indentationRules.increaseIndentPattern)
const continues = new RegExp(configuration.onEnterRules[0].beforeText)

test("a line that leaves a bracket open indents the next one", () => {
  for (const line of [
    "let r = {",
    "effect fn f -> Unit = do {",
    "let xs = [",
    "f (a,",
    'fetch "http://a" {',
  ]) {
    expect(opens.test(line)).toBe(true)
  }
  for (const line of ["let r = { a: 1 }", "// let r = {", 'let s = "{"']) {
    expect(opens.test(line)).toBe(false)
  }
})

test("Enter goes one level deeper where the right side is still to come", () => {
  expect(configuration.onEnterRules[0].action.indent).toBe("indent")
  for (const line of [
    "fn f x: Int -> Int =",
    "  Just x ->",
    "  \\v -> ",
    "if a then",
    "else",
    'let a = "http://b" ==c =',
  ]) {
    expect(continues.test(line)).toBe(true)
  }
  for (const line of [
    "a ==",
    "a <=",
    "let a = 1",
    "// a =",
    "let a = 1 // b =",
    "x.then",
    "somethen",
    'let s = "a =',
  ]) {
    expect(continues.test(line)).toBe(false)
  }
})
