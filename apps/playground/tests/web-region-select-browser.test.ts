import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser } from "playwright"
import { launchTestBrowser } from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(
  root,
  "examples/spec/fixtures/projects/web-region-select"
)
const output = resolve(root, "target/web-region-select-browser")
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

test("a select in a region shows the option that the program writes", async () => {
  if (browser === undefined || server === undefined) {
    throw new Error("region select browser harness did not start")
  }
  const page = await browser.newPage()
  await page.goto(`http://127.0.0.1:${server.port}/`)
  await page.locator("select.keyed").waitFor()
  const shown = () =>
    page
      .locator("select")
      .evaluateAll((selects) =>
        selects.map((select) => (select as HTMLSelectElement).value)
      )
  expect(await shown()).toEqual(["b", "b", "b", "b"])

  // A keyed region keeps the element, so what the user chose stays too.
  await page.locator("select.keyed").selectOption("a")
  await page.locator("select.own").selectOption("a")
  await page.locator("#note").click()
  await page.locator(".keyed-note", { hasText: "noted" }).waitFor()
  expect(await shown()).toEqual(["b", "a", "a", "a"])

  await page.locator("#extra").click()
  await page.locator("select.keyed option").nth(2).waitFor({
    state: "attached",
  })
  // The new options keep the choice of the user and of `bindValue`.
  expect(await shown()).toEqual(["b", "b", "a", "a"])

  await page.locator("#choose").click()
  await page.locator('select.keyed[value="c"]').waitFor()
  expect(await shown()).toEqual(["c", "c", "a", "a"])
  await page.close()
}, 60_000)
