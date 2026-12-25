import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser } from "playwright"
import { launchTestBrowser } from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(
  root,
  "examples/spec/fixtures/projects/web-nested-scroll"
)
const output = resolve(root, "target/web-nested-scroll-browser")
let browser: Browser | undefined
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
  browser = await launchTestBrowser()
}, 120_000)

afterAll(async () => {
  await browser?.close()
  await server?.stop(true)
}, 30_000)

test("only the element that scrolled calls onScroll", async () => {
  if (browser === undefined || server === undefined) {
    throw new Error("nested scroll browser harness did not start")
  }
  const page = await browser.newPage()
  await page.goto(`http://127.0.0.1:${server.port}/`)
  const log = page.locator("#log")
  const scroll = async (id: string, top: number) => {
    await page.locator(id).evaluate((element, top) => {
      element.scrollTop = top
    }, top)
    // The scroll event comes with the next frame.
    await page.evaluate(
      () =>
        new Promise((done) =>
          requestAnimationFrame(() => requestAnimationFrame(done))
        )
    )
  }

  await scroll("#plain", 50)
  await scroll("#handled", 30)
  await scroll("#outer", 20)
  await page.waitForFunction(() =>
    document.querySelector("#log")?.textContent?.includes("outer 20")
  )
  expect(await log.textContent()).toBe("inner 30.0;outer 20.0;")
  await page.close()
}, 30_000)
