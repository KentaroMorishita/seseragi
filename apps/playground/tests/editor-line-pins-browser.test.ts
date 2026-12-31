import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser, Page } from "playwright"
import {
  closeTestEngines,
  launchTestEngines,
  type TestEngine,
  testEngines,
} from "./browser-test-support"

let browsers: ReadonlyMap<TestEngine, Browser> = new Map()
let server: ReturnType<typeof Bun.serve> | undefined

beforeAll(async () => {
  const build = await Bun.build({
    entrypoints: [resolve(import.meta.dir, "editor-line-pins-page.ts")],
    target: "browser",
    format: "esm",
  })
  const script = await build.outputs[0]!.text()
  // WebKit selects past the editor only when the pin has a box of its own.
  const style = Bun.file(resolve(import.meta.dir, "../src/tour/tour.css"))
  server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch: (request) => {
      const { pathname } = new URL(request.url)
      if (pathname === "/tour.css") return new Response(style)
      if (pathname === "/page.js") {
        return new Response(script, {
          headers: { "content-type": "text/javascript" },
        })
      }
      return new Response(
        '<!doctype html><link rel="stylesheet" href="/tour.css"><body><script type="module" src="/page.js"></script></body>',
        { headers: { "content-type": "text/html" } }
      )
    },
  })
  browsers = await launchTestEngines()
}, 60_000)

afterAll(async () => {
  await closeTestEngines(browsers)
  await server?.stop(true)
})

async function withPage(
  engine: TestEngine,
  check: (page: Page) => Promise<void>
): Promise<void> {
  const page = await browsers.get(engine)!.newPage()
  try {
    await page.goto(server!.url.href)
    await page.locator(".cm-line-pin").first().waitFor({ state: "attached" })
    await page.locator(".cm-content").focus()
    await check(page)
  } finally {
    await page.close()
  }
}

const source = (page: Page) =>
  page.evaluate(() => (window as unknown as { source(): string }).source())

async function expectSource(page: Page, expected: string): Promise<void> {
  await page
    .waitForFunction(
      (expected) =>
        (window as unknown as { source(): string }).source() === expected,
      expected,
      { timeout: 5_000 }
    )
    .catch(() => undefined)
  expect(await source(page)).toBe(expected)
}

/** Selects as the browser's own menu does. The editor sees no key. */
async function selectAll(page: Page): Promise<void> {
  const selected = await page.evaluate(() => {
    document.execCommand("selectAll")
    return getSelection()?.toString()
  })
  expect(selected).toBe("one\ntwo\nthree")
  // The editor reads the selection after the browser reports the change.
  await page.waitForTimeout(100)
}

/** The label of the pin on each line. */
const pins = (page: Page) =>
  page
    .locator(".cm-line")
    .evaluateAll((lines) =>
      lines.map((line) =>
        line.classList.contains("cm-line-pin")
          ? line.getAttribute("data-label")
          : null
      )
    )

for (const engine of testEngines) {
  test(`${engine}: Select All with a pin on the first line replaces the source`, async () => {
    await withPage(engine, async (page) => {
      await selectAll(page)
      await page.keyboard.type("new")
      await expectSource(page, "new")
    })
    await withPage(engine, async (page) => {
      await selectAll(page)
      await page.keyboard.press("Backspace")
      await expectSource(page, "")
    })
    await withPage(engine, async (page) => {
      await selectAll(page)
      await page.locator(".cm-content").evaluate((content) => {
        const clipboardData = new DataTransfer()
        clipboardData.setData("text/plain", "pasted\ntext")
        content.dispatchEvent(
          new ClipboardEvent("paste", {
            clipboardData,
            bubbles: true,
            cancelable: true,
          })
        )
      })
      await expectSource(page, "pasted\ntext")
    })
  }, 30_000)

  test(`${engine}: a pin stays with its line`, async () => {
    await withPage(engine, async (page) => {
      expect(await pins(page)).toEqual(["1", null, "2"])
      await page.keyboard.press("ControlOrMeta+End")
      await page.keyboard.type("!")
      await page.keyboard.press("ArrowUp")
      await page.keyboard.press("End")
      await page.keyboard.press("Enter")
      await page.keyboard.type("x")
      await expectSource(page, "one\ntwo\nx\nthree!")
      expect(await pins(page)).toEqual(["1", null, null, "2"])
      // A line that joins the one before it gives up its pin.
      await page.keyboard.press("ArrowDown")
      await page.keyboard.press("Home")
      await page.keyboard.press("Backspace")
      await expectSource(page, "one\ntwo\nxthree!")
      expect(await pins(page)).toEqual(["1", null, null])
    })
  }, 30_000)

  test(`${engine}: a pin stays when the lines around it change`, async () => {
    // The source is "one\ntwo\nthree". The pins are on "one" and "three".
    for (const [name, from, to, insert, expected] of [
      ["the line before is deleted", 4, 8, "", ["1", "2"]],
      ["the line before is replaced", 4, 8, "a\nb\n", ["1", null, null, "2"]],
      [
        "a line break comes before the line",
        7,
        7,
        "\n",
        ["1", null, null, "2"],
      ],
      [
        "a line comes before the first line",
        0,
        0,
        "x\n",
        [null, "1", null, "2"],
      ],
      ["text comes at the start of the line", 8, 8, "x", ["1", null, "2"]],
      ["the first line is deleted", 0, 4, "", ["1", "2"]],
      ["all lines before are deleted", 0, 8, "", ["2"]],
      ["the pinned line is deleted", 7, 13, "", ["1", null]],
      ["all is replaced", 0, 13, "a\nb\nc", ["1", null, null]],
    ] as const) {
      await withPage(engine, async (page) => {
        await page.evaluate(
          ([from, to, insert]) =>
            (
              window as unknown as {
                replace(from: number, to: number, insert: string): void
              }
            ).replace(from, to, insert),
          [from, to, insert] as const
        )
        expect({ name, pins: await pins(page) }).toEqual({
          name,
          pins: [...expected],
        })
      })
    }
  }, 30_000)

  test(`${engine}: a pin moves with its line`, async () => {
    await withPage(engine, async (page) => {
      await page.keyboard.press("ControlOrMeta+End")
      await page.keyboard.press("Alt+ArrowUp")
      await expectSource(page, "one\nthree\ntwo")
      expect(await pins(page)).toEqual(["1", "2", null])
      await page.keyboard.press("Alt+ArrowDown")
      await expectSource(page, "one\ntwo\nthree")
      expect(await pins(page)).toEqual(["1", null, "2"])
    })
  }, 30_000)
}
