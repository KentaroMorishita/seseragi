import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser } from "playwright"
import { launchTestBrowser } from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(
  root,
  "examples/spec/fixtures/projects/web-nested-handlers"
)
const output = resolve(root, "target/web-nested-handlers-browser")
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

test("an event reaches the handlers outwards until one stops it", async () => {
  if (browser === undefined || server === undefined) {
    throw new Error("nested handlers browser harness did not start")
  }
  const page = await browser.newPage()
  await page.goto(`http://127.0.0.1:${server.port}/`)
  let seen = ""
  // The rest of the log after `act`, which ends with `last`.
  const added = async (act: () => Promise<void>, last: string) => {
    await act()
    await page.waitForFunction(
      ([seen, last]) => {
        const log = document.querySelector("#log")?.textContent ?? ""
        return log.length > seen.length && log.endsWith(last)
      },
      [seen, last] as const
    )
    const log = (await page.locator("#log").textContent()) ?? ""
    const rest = log.slice(seen.length)
    seen = log
    return rest
  }
  const click = (id: string) => () => page.locator(id).click()
  const press = (key: string) => () => page.locator("#plain").press(key)

  expect(await added(click("#plain"), "outer click;")).toBe(
    "middle click;outer click;"
  )
  expect(await added(click("#handled"), "outer click;")).toBe(
    "handled click;middle click;outer click;"
  )
  expect(await added(click("#stopped"), "stopped click;")).toBe(
    "stopped click;"
  )
  expect(await added(click("#prevented"), "outer click;")).toBe(
    "prevented click;middle click;outer click;"
  )
  expect(await added(press("a"), "outer a;")).toBe("plain a;outer a;")
  expect(await added(press("Escape"), "outer Escape;")).toBe("outer Escape;")
  expect(await added(press("s"), "plain;")).toBe("plain;")
  // Nothing of the stopped key arrives later.
  expect(await added(press("b"), "outer b;")).toBe("plain b;outer b;")
  await page.close()
}, 30_000)
