import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import { type Browser, chromium, type Page, webkit } from "playwright"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(root, "examples/spec/fixtures/projects/web-form-reset")
const output = resolve(root, "target/web-form-reset-browser")
const engines = { chromium, webkit }
const browsers = new Map<string, Browser>()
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
  await Promise.all(
    Object.entries(engines).map(async ([name, engine]) => {
      browsers.set(name, await engine.launch())
    })
  )
}, 120_000)

afterAll(async () => {
  await Promise.all([...browsers.values()].map((browser) => browser.close()))
  await server?.stop(true)
}, 30_000)

const shown = (page: Page) =>
  page.evaluate(() => {
    const value = (id: string) =>
      (document.getElementById(id) as HTMLInputElement).value
    return {
      bound: ["input", "area", "select", "outside", "region"].map(value),
      checked: (document.getElementById("check") as HTMLInputElement).checked,
      free: ["free", "free-select"].map(value),
      twins: [...document.querySelectorAll<HTMLInputElement>(".twin")].map(
        (twin) => twin.value
      ),
    }
  })

for (const name of Object.keys(engines)) {
  test(`${name}: a reset keeps bound controls on their Signal`, async () => {
    const page = await browsers.get(name)!.newPage()
    try {
      await page.goto(`http://127.0.0.1:${server!.port}/`)
      await page.locator("#region").waitFor()
      await page.locator("#input").fill("c")
      await page.locator("#check").uncheck()
      await page.locator("#free").fill("typed")
      await page.locator("#free-select").selectOption("c")
      await page.locator('#region[value="c"]').waitFor()
      const bound = ["c", "c", "c", "c", "c"]
      const twins = ["c", "c"]
      const before = { bound, checked: false, free: ["typed", "c"], twins }
      expect(await shown(page)).toEqual(before)

      const settle = () =>
        page.evaluate(() => new Promise((done) => setTimeout(done, 50)))

      // A canceled reset changes nothing.
      await page.evaluate(() =>
        document
          .getElementById("form")!
          .addEventListener("reset", (event) => event.preventDefault(), {
            once: true,
          })
      )
      await page.locator("#restore").click()
      await settle()
      expect(await shown(page)).toEqual(before)

      await page.locator("#restore").click()
      await settle()
      const after = { bound, checked: false, free: ["a", "b"], twins }
      expect(await shown(page)).toEqual(after)

      await page.evaluate(() =>
        (document.getElementById("form") as HTMLFormElement).reset()
      )
      await settle()
      expect(await shown(page)).toEqual(after)

      // The controls still follow the program.
      await page.locator("#input").fill("b")
      await page.locator('#region[value="b"]').waitFor()
      expect((await shown(page)).bound).toEqual(["b", "b", "b", "b", "b"])
    } finally {
      await page.close()
    }
  }, 30_000)
}
