import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser, Page } from "playwright"
import {
  closeTestEngines,
  launchTestEngines,
  type TestEngine,
  testEngines,
} from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(root, "examples/spec/fixtures/projects/web-split-input")
const output = resolve(root, "target/web-split-input-browser")
let browsers: ReadonlyMap<TestEngine, Browser> = new Map()
let server: ReturnType<typeof Bun.serve> | undefined

// The first test file that needs the CLI waits for cargo to build it.
beforeAll(async () => {
  const cli = await ensureSeseragiCli()
  await runCommand([cli, "build", fixture, "--out-dir", output])
  server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(request) {
      const { pathname } = new URL(request.url)
      const path = resolve(
        output,
        `.${pathname === "/" ? "/index.html" : pathname}`
      )
      return path.startsWith(`${output}/`)
        ? new Response(Bun.file(path))
        : new Response("Forbidden", { status: 403 })
    },
  })
  browsers = await launchTestEngines()
}, 120_000)

afterAll(async () => {
  await closeTestEngines(browsers)
  await server?.stop(true)
}, 30_000)

async function withPage(
  engine: TestEngine,
  run: (page: Page) => Promise<void>
): Promise<void> {
  const browser = browsers.get(engine)
  if (browser === undefined || server === undefined) {
    throw new Error("split input browser harness did not start")
  }
  const page = await browser.newPage()
  try {
    await page.goto(`http://127.0.0.1:${server.port}/`)
    await page.locator("#text").focus()
    await run(page)
  } finally {
    await page.close()
  }
}

/** Inserts text at the caret as an input method does. */
async function type(page: Page, text: string): Promise<void> {
  // A lone surrogate does not survive the protocol to the browser.
  const units = Array.from(text.split(""), (unit) => unit.charCodeAt(0))
  await page.locator("#text").evaluate((element, units) => {
    const control = element as HTMLTextAreaElement
    control.setRangeText(
      String.fromCharCode(...units),
      control.selectionStart,
      control.selectionEnd,
      "end"
    )
    control.dispatchEvent(new InputEvent("input", { bubbles: true }))
  }, units)
}

const units = (page: Page) =>
  page
    .locator("#text")
    .evaluate((element) =>
      Array.from((element as HTMLTextAreaElement).value.split(""), (unit) =>
        unit.charCodeAt(0)
      )
    )

type Key = Readonly<{
  type: "keydown" | "keyup"
  key: string
  code?: string
  repeat?: boolean
  isComposing?: boolean
  keyCode?: number
}>

/** Sends keys, and returns whether the page prevented one of them. */
const press = (page: Page, keys: ReadonlyArray<Key>) =>
  page.locator("#text").evaluate(
    (element, keys) =>
      keys
        .map(({ type, code, ...init }) => {
          const event = new KeyboardEvent(type, {
            code: code ?? init.key,
            bubbles: true,
            cancelable: true,
            ...init,
          })
          // WebKit ignores the key code of the constructor.
          Object.defineProperty(event, "keyCode", { value: init.keyCode ?? 0 })
          element.dispatchEvent(event)
          return event.defaultPrevented
        })
        .includes(true),
    keys
  )

const expectLog = async (page: Page, log: string) => {
  await page
    .waitForFunction(
      (log) => document.querySelector("#log")?.textContent === log,
      log,
      { timeout: 5_000 }
    )
    .catch(() => undefined)
  expect(await page.locator("#log").textContent()).toBe(log)
}

for (const engine of testEngines) {
  test(`${engine}: two halves of a character make one action`, async () => {
    await withPage(engine, async (page) => {
      await type(page, "a")
      await type(page, "\uD83D")
      // A render while the control waits must not write the old value back.
      await page.locator("#text").dispatchEvent("keydown", { key: "k" })
      await page.waitForTimeout(100)
      expect(await units(page)).toEqual([0x61, 0xd83d])
      await type(page, "\uDE00")
      await expectLog(page, "input a;key k;input a😀;")
      await type(page, "b")
      await expectLog(page, "input a;key k;input a😀;input a😀b;")
      expect(await page.locator("#text").inputValue()).toBe("a😀b")
    })
  }, 30_000)

  test(`${engine}: a half that stays is replaced, and typing goes on`, async () => {
    await withPage(engine, async (page) => {
      await type(page, "\uD83D")
      await type(page, "x")
      await expectLog(page, "input \uFFFDx;")
      expect(await units(page)).toEqual([0xfffd, 0x78])
      await type(page, "y")
      await expectLog(page, "input \uFFFDx;input \uFFFDxy;")
      // The second half alone has nothing to wait for.
      await type(page, "\uDE00")
      await expectLog(
        page,
        "input \uFFFDx;input \uFFFDxy;input \uFFFDxy\uFFFD;"
      )
    })
  }, 30_000)

  test(`${engine}: leaving the control ends the wait`, async () => {
    await withPage(engine, async (page) => {
      await type(page, "\uD83D")
      await page.locator("#render").click()
      await expectLog(page, "input \uFFFD;render;")
      expect(await units(page)).toEqual([0xfffd])
      // Renders go on afterwards.
      await page.locator("#render").click()
      await expectLog(page, "input \uFFFD;render;render;")
    })
  }, 30_000)

  test(`${engine}: change and submit come after the waiting input`, async () => {
    await withPage(engine, async (page) => {
      await type(page, "\uD83D")
      await page.locator("#text").dispatchEvent("change")
      await expectLog(page, "input \uFFFD;change \uFFFD;")
      await type(page, "\uD83D")
      await page
        .locator("form")
        .evaluate((form) => (form as HTMLFormElement).requestSubmit())
      await expectLog(
        page,
        "input \uFFFD;change \uFFFD;input \uFFFD\uFFFD;submit;"
      )
    })
  }, 30_000)

  test(`${engine}: a composition can follow a half`, async () => {
    await withPage(engine, async (page) => {
      const control = page.locator("#text")
      await type(page, "\uD83D")
      await control.dispatchEvent("compositionstart")
      await type(page, "あ")
      await control.dispatchEvent("compositionend")
      await expectLog(page, "input \uFFFDあ;")
      await control.dispatchEvent("keydown", { key: "k" })
      await expectLog(page, "input \uFFFDあ;key k;")
    })
  }, 30_000)

  test(`${engine}: keys that an input method takes reach no handler`, async () => {
    const down = (key: string, more: Partial<Key> = {}): Key => ({
      type: "keydown",
      key,
      ...more,
    })
    const up = (key: string, more: Partial<Key> = {}): Key => ({
      type: "keyup",
      key,
      ...more,
    })
    await withPage(engine, async (page) => {
      // The release of the Enter that ends a composition comes after it.
      expect(
        await press(page, [
          down("Enter", { isComposing: true, keyCode: 229 }),
          up("Enter"),
        ])
      ).toBe(false)
      // Safari sends that Enter when the composition is over.
      await press(page, [down("Enter", { keyCode: 229 }), up("Enter")])
      await press(page, [down("Enter"), up("Enter")])
      await expectLog(page, "key Enter;up Enter;")
    })
    await withPage(engine, async (page) => {
      // A key pressed before the composition and released during it.
      await press(page, [
        down("Shift"),
        down("a", { isComposing: true, keyCode: 229 }),
        up("Shift", { isComposing: true }),
        up("a", { isComposing: true }),
      ])
      await expectLog(page, "key Shift;up Shift;")
    })
    await withPage(engine, async (page) => {
      // A key held down into a composition, and one held down out of it.
      await press(page, [
        down("a"),
        down("a", { repeat: true, isComposing: true, keyCode: 229 }),
        up("a"),
        down("Enter", { keyCode: 229 }),
        down("Enter", { repeat: true }),
        up("Enter"),
      ])
      await expectLog(page, "key a;up a;")
    })
    await withPage(engine, async (page) => {
      // The release of the first Enter never comes.
      await press(page, [
        down("Enter", { keyCode: 229 }),
        down("Enter"),
        up("Enter"),
      ])
      await press(page, [down("b", { keyCode: 229 })])
      await page.evaluate(() => window.dispatchEvent(new Event("blur")))
      await press(page, [up("b")])
      // Keys without a code are told apart by their name.
      await press(page, [
        down("Unidentified", { code: "", keyCode: 229 }),
        up("c", { code: "" }),
        up("Unidentified", { code: "" }),
      ])
      await expectLog(page, "key Enter;up Enter;up b;up c;")
    })
  }, 30_000)
}
