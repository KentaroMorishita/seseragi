import { expect, test } from "bun:test"
import { intDebug } from "../src/show"
import * as t from "../src/test"

const options = {
  seed: "9223372036854775807",
  jobs: 1,
  timeoutMs: 1000,
  cleanupGraceMs: 100,
}

test("property generates only selected trials and replays from the full seed", async () => {
  const draws: number[] = []
  const unexpected = (): never => {
    throw new Error("unexpected evaluation")
  }
  const property = t.property(
    "draws",
    2,
    (n) => {
      draws.push(n)
      return n
    },
    unexpected,
    () => true,
    { debug: unexpected }
  )
  const tests = t.suite("laws", [
    property,
    t.skip(
      "later",
      t.property("ignored", 1, unexpected, unexpected, unexpected, intDebug)
    ),
    t.functorLaws("map", () => true, unexpected),
  ])
  expect(draws).toEqual([])
  const modules = [{ name: "example", tests }]
  for (let i = 0; i < 2; i++) {
    expect(
      await t.runTestModules(modules, { ...options, filter: "draws" })
    ).toBe(0)
  }
  expect(draws).toEqual([
    496452743748888, 882698540604443, 496452743748888, 882698540604443,
  ])
  expect(
    await t.runTestModules(modules, { ...options, filter: "identity" })
  ).toBe(0)
  expect(
    await t.runTestModules(modules, { ...options, filter: "ignored" })
  ).toBe(0)
})
