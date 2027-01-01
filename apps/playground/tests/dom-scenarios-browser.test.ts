import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { dirname, resolve } from "node:path"
import type { Browser } from "playwright"
import {
  closeTestEngines,
  launchTestEngines,
  type TestEngine,
  testEngines,
} from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"
import {
  type DomScenario,
  parseDomScenario,
  runDomScenario,
} from "./dom-scenario-support"
import { readProjectStdout } from "./project-stdout"

const examples = resolve(import.meta.dir, "../../../examples/spec")
const scenarios: Array<{
  name: string
  source: string
  output: string
  scenario: DomScenario
}> = []
let browsers: ReadonlyMap<TestEngine, Browser> = new Map()
let directory = ""

for (const path of [
  ...new Bun.Glob("{lessons,fixtures}/**/*services.json").scanSync(examples),
].sort()) {
  const services = resolve(examples, path)
  const scenario = parseDomScenario(await Bun.file(services).json())
  if (scenario === undefined) continue
  scenarios.push({
    name: path.replace(/[./]services\.json$/, ""),
    // A project has it in its directory, a lesson beside its source.
    source: path.endsWith("/services.json")
      ? dirname(services)
      : services.replace(/\.services\.json$/, ".ssrg"),
    output: `scenario-${scenarios.length}`,
    scenario,
  })
}

async function expectedStdout(source: string): Promise<string | undefined> {
  if (!source.endsWith(".ssrg")) {
    if (await Bun.file(resolve(source, "project.expect.json")).exists()) {
      return readProjectStdout(source)
    }
    const file = Bun.file(resolve(source, "expected.stdout"))
    return (await file.exists()) ? await file.text() : undefined
  }
  const comment = (await Bun.file(source).text()).split(
    "// Expected stdout:\n"
  )[1]
  return comment?.replace(/^\/\/ ?/gm, "")
}

beforeAll(async () => {
  directory = await mkdtemp(resolve(tmpdir(), "seseragi-dom-scenarios-"))
  const cli = await ensureSeseragiCli()
  browsers = await launchTestEngines()
  await Promise.all(
    scenarios.map(({ source, output }) =>
      runCommand([
        cli,
        "build",
        source,
        ...(source.endsWith(".ssrg") ? ["--target", "web"] : []),
        "--out-dir",
        resolve(directory, output),
      ])
    )
  )
}, 120_000)

afterAll(async () => {
  await closeTestEngines(browsers)
  await rm(directory, { recursive: true, force: true })
}, 60_000)

function run(
  output: string,
  scenario: DomScenario,
  engine: TestEngine = "chromium"
): Promise<string> {
  const browser = browsers.get(engine)
  if (browser === undefined) throw new Error("the browser did not start")
  return runDomScenario(browser, resolve(directory, output), scenario)
}

test("finds the scenarios of lessons and projects", () => {
  const names = scenarios.map(({ name }) => name)
  expect(names).toContain("lessons/30-interactive-dom")
  expect(names).toContain("fixtures/projects/dom-signal-lifecycle")
})

for (const { name, source, output, scenario } of scenarios) {
  for (const engine of testEngines) {
    test(`${name} in ${engine}`, async () => {
      const stdout = await run(output, scenario, engine)
      const expected = await expectedStdout(source)
      if (expected !== undefined) expect(stdout).toBe(expected)
    }, 60_000)
  }
}

describe("a scenario that does not match its program fails", () => {
  const lesson = () => {
    const found = scenarios.find(({ name }) => name.startsWith("lessons/30-"))
    if (found === undefined) throw new Error("missing lesson 30")
    return found
  }
  const [increment, stop] = lesson().scenario.events
  if (increment === undefined || stop === undefined) {
    throw new Error("lesson 30 must have two events")
  }
  const cases: Array<[string, Partial<DomScenario>, string]> = [
    ["the initial HTML", { expected: { mountHtml: "<p></p>" } }, "the mount"],
    [
      "the HTML after an event",
      { events: [{ ...increment, afterHtml: "<p></p>" }, stop] },
      "after event 0",
    ],
    [
      "a selector without a match",
      { events: [{ ...increment, selector: "#missing" }] },
      "#missing matches 0 elements",
    ],
    [
      "a selector with two matches",
      { events: [{ ...increment, selector: "button" }] },
      "button matches 2 elements",
    ],
    [
      "the number of publications",
      { expected: { contentPublications: 7 } },
      "contentPublications",
    ],
    [
      "the number of listeners",
      { expected: { activeListeners: 1 } },
      "activeListeners",
    ],
    ["an event after the end", { events: [stop, increment] }, "ended before"],
  ]
  for (const [name, change, message] of cases) {
    test(name, async () => {
      const { output, scenario } = lesson()
      await expect(run(output, { ...scenario, ...change })).rejects.toThrow(
        message
      )
    }, 60_000)
  }
})

test("rejects a scenario with a wrong field", () => {
  const parse = (event: object, expected: object = {}) =>
    parseDomScenario({
      schema: 1,
      dom: {
        document: "",
        events: [{ selector: "#a", ...event }],
        expected,
      },
    })
  expect(parse({ type: "input", value: "a" })?.events).toHaveLength(1)
  expect(() => parse({ type: "input", value: 1 })).toThrow("must be a string")
  expect(() => parse({ type: "click", value: "a" })).toThrow("is not a field")
  expect(() => parse({ type: "wheel" })).toThrow("is not an event")
  expect(() => parse({ type: "click" }, { reconciliations: 1 })).toThrow(
    "dom.expected.reconciliations is not a field"
  )
})
