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
const fixture = resolve(root, "examples/spec/fixtures/projects/web-mount-edges")
const output = resolve(root, "target/web-mount-edges-browser")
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
    throw new Error("mount edges browser harness did not start")
  }
  const page = await browser.newPage()
  try {
    await page.goto(`http://127.0.0.1:${server.port}/`)
    await page.locator("#close").waitFor()
    await run(page)
  } finally {
    await page.close()
  }
}

/** Waits until the log reads exactly `entries`. */
async function logged(page: Page, entries: string): Promise<void> {
  await page.waitForFunction(
    (expected) => document.querySelector("#log")?.textContent === expected,
    entries,
    { timeout: 5_000 }
  )
}

for (const engine of testEngines) {
  test(`${engine}: a mount leaves the handlers of a mount inside it alone`, async () => {
    await withPage(engine, async (page) => {
      // The inner button has the first handler of its mount, as `save` has.
      await page.locator("#close").click()
      await page.locator("#save").click()
      const entries = async () =>
        (await page.locator("#log").textContent())?.split(";").sort().join(";")
      await page.waitForFunction(() =>
        document.querySelector("#log")?.textContent?.includes("save;")
      )
      expect(await entries()).toBe(";close;pressed;save")
    })
  }, 30_000)

  test(`${engine}: onWheel prevents scrolling in a mount on body`, async () => {
    await withPage(engine, async (page) => {
      const prevented = await page.locator("#wheel").evaluate((element) => {
        const event = new WheelEvent("wheel", {
          bubbles: true,
          cancelable: true,
          deltaY: 100,
        })
        element.dispatchEvent(event)
        return event.defaultPrevented
      })
      expect(prevented).toBe(true)
      await logged(page, "zoomed;")
    })
  }, 30_000)

  test(`${engine}: a bound select keeps its value when its options change`, async () => {
    await withPage(engine, async (page) => {
      for (const id of ["#choice", "#early"]) {
        expect(await page.locator(id).inputValue()).toBe("b")
      }
      await page.locator("#load").click()
      for (const id of ["#choice", "#early"]) {
        await page.locator(`${id} option[value="c"]`).waitFor({
          state: "attached",
        })
        expect(await page.locator(id).inputValue()).toBe("b")
      }
    })
  }, 30_000)

  test(`${engine}: a bound select shows its value once the options have it`, async () => {
    await withPage(engine, async (page) => {
      const offer = async (names: string) => {
        await page.locator(`#${names}`).click()
        await page.waitForFunction(
          (expected) =>
            ["choice", "early", "first"].every((id) => {
              const select = document.getElementById(id) as HTMLSelectElement
              const options = [...select.options].map(({ value }) => value)
              return options.join("") === expected
            }),
          names
        )
        return Promise.all(
          ["#choice", "#early", "#first"].map((id) =>
            page.locator(id).inputValue()
          )
        )
      }
      // "#first" has the option "x" and the written value "b" at the start.
      expect(await page.locator("#first").inputValue()).toBe("b")
      // The browser shows "x" while "b" is missing. Nobody chose it.
      expect(await offer("x")).toEqual(["x", "x", "x"])
      expect(await offer("xb")).toEqual(["b", "b", "b"])
      expect(await offer("xzw")).toEqual(["x", "x", "x"])
      await page.locator("#early").selectOption("z")
      expect(await offer("xzb")).toEqual(["b", "z", "b"])
      expect(await offer("xb")).toEqual(["b", "b", "b"])
    })
  }, 30_000)

  test(`${engine}: a kept select follows the value that is written to it`, async () => {
    await withPage(engine, async (page) => {
      const select = page.locator("#written")
      const write = async (id: string, options: string) => {
        await page.locator(`#${id}`).click()
        await page.waitForFunction((expected) => {
          const element = document.getElementById("written")
          return (
            [...(element as HTMLSelectElement).options]
              .map(({ value }) => value)
              .join("") === expected
          )
        }, options)
        return select.inputValue()
      }
      // "a" is written, and "x" is the only option.
      expect(await select.inputValue()).toBe("x")
      expect(await write("form-b", "xab")).toBe("b")
      await write("form-c", "xab")
      expect(await write("form-cc", "xabc")).toBe("c")
      // The user's choice stays while the written value does.
      await select.selectOption("a")
      expect(await write("form-ca", "ca")).toBe("a")
      expect(await write("form-b", "xab")).toBe("b")
    })
  }, 30_000)

  test(`${engine}: styleTarget takes the names of html.style and of CSS`, async () => {
    await withPage(engine, async (page) => {
      expect(
        await page
          .locator("#box")
          .evaluate(({ style }) => [
            style.backgroundColor,
            style.borderTopWidth,
          ])
      ).toEqual(["red", "2px"])
    })
  }, 30_000)
}
