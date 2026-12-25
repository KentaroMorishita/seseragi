import { join } from "node:path"
import type { Browser, Page } from "playwright"

// Runs a DOM scenario of a project fixture, as spec 13.12 defines it.

const KEYBOARD_FIELDS = {
  key: "string",
  code: "string",
  repeat: "boolean",
  altKey: "boolean",
  controlKey: "boolean",
  metaKey: "boolean",
  shiftKey: "boolean",
} as const
const MOUSE_FIELDS = {
  button: "number",
  clientX: "number",
  clientY: "number",
  altKey: "boolean",
  controlKey: "boolean",
  metaKey: "boolean",
  shiftKey: "boolean",
} as const
const EVENT_FIELDS: Readonly<Record<string, Readonly<Record<string, string>>>> =
  {
    click: {},
    input: { value: "string" },
    change: { value: "string" },
    keydown: KEYBOARD_FIELDS,
    mousedown: MOUSE_FIELDS,
    mouseup: MOUSE_FIELDS,
  }
const EXPECTED_FIELDS = {
  mountHtml: "string",
  finalHtml: "string",
  contentPublications: "number",
  activeListeners: "number",
  activeSubscriptions: "number",
} as const

export type DomScenarioEvent = Readonly<{
  selector: string
  type: string
  afterHtml?: string
  fields: Readonly<Record<string, string | number | boolean>>
}>

export type DomScenario = Readonly<{
  document: string
  events: readonly DomScenarioEvent[]
  expected: Readonly<{
    mountHtml?: string
    finalHtml?: string
    contentPublications?: number
    activeListeners?: number
    activeSubscriptions?: number
  }>
}>

function record(value: unknown, at: string): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error(`${at} must be an object`)
  }
  return value as Record<string, unknown>
}

function checkFields(
  value: Record<string, unknown>,
  fields: Readonly<Record<string, string>>,
  at: string
): void {
  for (const [name, field] of Object.entries(value)) {
    const type = fields[name]
    if (type === undefined) throw new Error(`${at}.${name} is not a field`)
    if (typeof field !== type)
      throw new Error(`${at}.${name} must be a ${type}`)
  }
}

/** Reads the `dom` part of a services.json, or undefined without one. */
export function parseDomScenario(services: unknown): DomScenario | undefined {
  const root = record(services, "services")
  if (root.dom === undefined) return undefined
  if (root.schema !== 1) throw new Error("services.schema must be 1")
  const dom = record(root.dom, "dom")
  const expected = record(dom.expected, "dom.expected")
  checkFields(expected, EXPECTED_FIELDS, "dom.expected")
  if (typeof dom.document !== "string") {
    throw new Error("dom.document must be a string")
  }
  if (!Array.isArray(dom.events)) throw new Error("dom.events must be an array")
  const events = dom.events.map((value: unknown, index): DomScenarioEvent => {
    const at = `dom.events[${index}]`
    const { selector, type, afterHtml, ...fields } = record(value, at)
    if (typeof selector !== "string" || typeof type !== "string") {
      throw new Error(`${at} must have a selector and a type`)
    }
    if (afterHtml !== undefined && typeof afterHtml !== "string") {
      throw new Error(`${at}.afterHtml must be a string`)
    }
    const allowed = EVENT_FIELDS[type]
    if (allowed === undefined) {
      throw new Error(`${at}.type ${type} is not an event of a scenario`)
    }
    checkFields(fields, allowed, at)
    return {
      selector,
      type,
      afterHtml,
      fields: fields as DomScenarioEvent["fields"],
    }
  })
  return { document: dom.document, events, expected }
}

type ScenarioWindow = typeof globalThis & {
  domScenario: {
    trace: Array<{
      type: string
      operation?: string
      activeListeners: number
      activeSubscriptions: number
    }>
    publications: number
    ended: boolean
  }
}

const TARGET = '<div id="app"></div>'
const INSTRUMENTATION = "mounted, instrumentation) {"

function replaceOnce(source: string, from: string, to: string): string {
  if (source.split(from).length !== 2) {
    throw new Error(`the built page must contain ${from} exactly once`)
  }
  return source.replace(from, () => to)
}

const ORIGIN = "http://scenario.test"
const CONTENT_TYPES: Readonly<Record<string, string>> = {
  html: "text/html; charset=utf-8",
  js: "text/javascript; charset=utf-8",
  css: "text/css; charset=utf-8",
}

// Answers every request of the page from the built files, without a network.
async function servePage(
  page: Page,
  output: string,
  document: string
): Promise<void> {
  await page.route("**/*", async (route) => {
    const { origin, pathname } = new URL(route.request().url())
    const path = pathname === "/" ? "/index.html" : pathname
    const file = Bun.file(join(output, path))
    if (origin !== ORIGIN || !(await file.exists())) {
      await route.fulfill({ status: 404 })
      return
    }
    let body = await file.text()
    if (path === "/index.html") body = replaceOnce(body, TARGET, document)
    if (path === "/assets/app.js") {
      // The product passes no trace, so the default takes the one of the
      // test. It counts what cannot be seen in the document. The entry waits
      // for the program and its cleanup, so its last line marks the end.
      body = `${replaceOnce(
        body,
        INSTRUMENTATION,
        "mounted, instrumentation = { trace: (event) => globalThis.domScenario.trace.push(event) }) {"
      )}\nglobalThis.domScenario.ended = true;\n`
    }
    await route.fulfill({
      body,
      contentType:
        CONTENT_TYPES[path.split(".").at(-1) ?? ""] ??
        "application/octet-stream",
    })
  })
}

async function expectHtml(
  page: Page,
  expected: string | undefined,
  when: string
): Promise<void> {
  if (expected === undefined) return
  const actual = await page.evaluate(async (wanted) => {
    // The document without what the page and the runtime add to it.
    const html = (): string => {
      const body = document.body.cloneNode(true) as HTMLElement
      for (const script of body.querySelectorAll("script")) script.remove()
      for (const element of body.querySelectorAll("*")) {
        for (const { name } of [...element.attributes]) {
          if (name.startsWith("data-ssrg-")) element.removeAttribute(name)
        }
      }
      return body.innerHTML.trim()
    }
    // An update of a slow Effect arrives after the page was quiet.
    const deadline = performance.now() + 2_000
    while (html() !== wanted && performance.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 10))
    }
    return html()
  }, expected)
  if (actual !== expected) {
    throw new Error(`${when}\n  expected: ${expected}\n  actual:   ${actual}`)
  }
}

// Waits until the page has done nothing for a while. It counts turns of the
// page instead of time, so a slow machine does not end it early.
async function settle(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const { domScenario } = globalThis as ScenarioWindow
    const state = () =>
      `${domScenario.trace.length} ${domScenario.ended} ${document.body.innerHTML}`
    let last = state()
    for (let quiet = 0; quiet < 20; quiet += 1) {
      await new Promise((resolve) => setTimeout(resolve, 5))
      const next = state()
      if (next !== last) quiet = -1
      last = next
    }
  })
}

const status = (page: Page) =>
  page.evaluate(() => document.documentElement.dataset.seseragiStatus)

async function dispatch(page: Page, event: DomScenarioEvent): Promise<void> {
  const target = page.locator(event.selector)
  const count = await target.count()
  if (count !== 1) {
    throw new Error(`${event.selector} matches ${count} elements, not one`)
  }
  await target.evaluate((element, { type, fields }) => {
    const { value, controlKey, ...init } = fields
    if (value !== undefined) (element as HTMLInputElement).value = `${value}`
    const options = {
      bubbles: true,
      cancelable: true,
      ctrlKey: controlKey === true,
      ...init,
    }
    if (type === "click") (element as HTMLElement).click()
    else if (type === "keydown") {
      element.dispatchEvent(new KeyboardEvent(type, options))
    } else if (type.startsWith("mouse")) {
      element.dispatchEvent(new MouseEvent(type, options))
    } else element.dispatchEvent(new Event(type, { bubbles: true }))
  }, event)
}

/** Runs the scenario on a page built by the CLI and returns its console. */
export async function runDomScenario(
  browser: Browser,
  output: string,
  scenario: DomScenario
): Promise<string> {
  const { events, expected } = scenario
  const page = await browser.newPage()
  page.setDefaultTimeout(25_000)
  try {
    const stdout: string[] = []
    const errors: string[] = []
    page.on("console", (message) => {
      if (message.type() === "log") stdout.push(`${message.text()}\n`)
    })
    page.on("pageerror", (error) => errors.push(error.message))
    await page.addInitScript(() => {
      ;(globalThis as ScenarioWindow).domScenario = {
        trace: [],
        publications: 0,
        ended: false,
      }
    })
    await servePage(page, output, scenario.document)
    await page.goto(`${ORIGIN}/`)
    await page.waitForFunction(
      () => document.documentElement.dataset.seseragiStatus !== undefined
    )
    await expectHtml(page, expected.mountHtml, "after the mount")
    await page.evaluate(() => {
      const { domScenario } = globalThis as ScenarioWindow
      const target = document.querySelector("#app")
      if (target === null) return
      // Each publication changes the target in one batch. The end of the
      // program only removes its children.
      new MutationObserver((records) => {
        const rendered = records.some(
          (record) => record.target !== target || record.addedNodes.length > 0
        )
        if (rendered) domScenario.publications += 1
      }).observe(target, {
        childList: true,
        subtree: true,
        characterData: true,
        attributes: true,
      })
    })

    for (const [index, event] of events.entries()) {
      if ((await status(page)) !== "mounted") {
        throw new Error(`the program ended before event ${index}`)
      }
      await dispatch(page, event)
      await settle(page)
      await expectHtml(page, event.afterHtml, `after event ${index}`)
    }

    // A program that waits for more events ends with its page.
    const last = events.at(-1)
    if (events.length === 0 || last?.afterHtml !== undefined) {
      await page.evaluate(() => dispatchEvent(new Event("pagehide")))
    }
    await page.waitForFunction(
      () => (globalThis as ScenarioWindow).domScenario.ended
    )
    await expectHtml(page, expected.finalHtml, "after the program")
    const ended = await page.evaluate(() => {
      const { publications, trace } = (globalThis as ScenarioWindow).domScenario
      const last = trace.at(-1)
      return {
        contentPublications: publications,
        activeListeners: last?.activeListeners ?? 0,
        activeSubscriptions: last?.activeSubscriptions ?? 0,
      }
    })
    for (const name of [
      "contentPublications",
      "activeListeners",
      "activeSubscriptions",
    ] as const) {
      if (expected[name] !== undefined && expected[name] !== ended[name]) {
        throw new Error(
          `${name}\n  expected: ${expected[name]}\n  actual:   ${ended[name]}`
        )
      }
    }
    const end = await status(page)
    if (end === "failed" || end === "defect") {
      throw new Error(`the program ended as ${end}`)
    }
    if (errors.length > 0) throw new Error(errors.join("\n"))
    return stdout.join("")
  } finally {
    await page.close()
  }
}
