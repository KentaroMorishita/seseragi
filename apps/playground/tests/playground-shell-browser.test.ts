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
    entrypoints: [resolve(import.meta.dir, "playground-shell-page.ts")],
    target: "browser",
    format: "esm",
  })
  const script = await build.outputs[0]!.text()
  server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch: (request) =>
      new URL(request.url).pathname === "/page.js"
        ? new Response(script, {
            headers: { "content-type": "text/javascript" },
          })
        : new Response(
            '<!doctype html><body><script type="module" src="/page.js"></script></body>',
            { headers: { "content-type": "text/html" } }
          ),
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
    await check(page)
  } finally {
    await page.close()
  }
}

for (const engine of testEngines) {
  test(`${engine}: Escape inside the preview closes the fallback`, async () => {
    await withPage(engine, async (page) => {
      const surface = page.locator("#surface")
      const input = page.frameLocator("#preview").locator("#name")
      await page.locator("#fullscreen").click()
      expect(await surface.getAttribute("data-preview-fullscreen")).toBe(
        "fallback"
      )
      await input.press("a")
      expect(await surface.getAttribute("data-preview-fullscreen")).toBe(
        "fallback"
      )
      await input.press("Escape")
      await page
        .locator("#surface:not([data-preview-fullscreen])")
        .waitFor({ state: "attached", timeout: 5_000 })
      // The preview itself is kept.
      expect(await input.inputValue()).toBe("a")
    })
  }, 30_000)

  test(`${engine}: the right arrow only enters a folder with children`, async () => {
    await withPage(engine, async (page) => {
      const focused = () =>
        page.evaluate(() =>
          document.activeElement?.getAttribute("data-explorer-path")
        )
      const press = async (path: string) => {
        await page.locator(`[data-explorer-path="${path}"]`).focus()
        // The first press expands the folder, the second one enters it.
        await page.keyboard.press("ArrowRight")
        await page.locator(`[data-explorer-path="${path}"]`).focus()
        await page.keyboard.press("ArrowRight")
        return focused()
      }
      expect(await press("empty")).toBe("empty")
      expect(await press("full")).toBe("full/inner.ssrg")
    })
  }, 30_000)
}
