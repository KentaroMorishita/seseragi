import { afterAll, beforeAll, expect, test } from "bun:test"
import { resolve } from "node:path"
import type { Browser, Page } from "playwright"
import { launchTestBrowser } from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"

const root = resolve(import.meta.dir, "../../..")
const fixture = resolve(
  root,
  "examples/spec/fixtures/projects/web-kept-elements"
)
const output = resolve(root, "target/web-kept-elements-browser")
let browser: Browser | undefined
let server: ReturnType<typeof Bun.serve> | undefined
/** The HTML that the server puts in `#app`, for the page at `/hydrated`. */
let serverHtml = ""

// The first test file that needs the CLI waits for cargo to build it.
beforeAll(async () => {
  const cli = await ensureSeseragiCli()
  await runCommand([cli, "build", fixture, "--out-dir", output])
  server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request) {
      const { pathname } = new URL(request.url)
      if (pathname === "/hydrated") {
        const index = await Bun.file(resolve(output, "index.html")).text()
        return new Response(
          index.replace(
            '<div id="app"></div>',
            () => `<div id="app">${serverHtml}</div><i id="server"></i>`
          ),
          { headers: { "content-type": "text/html" } }
        )
      }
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

async function withPage(
  run: (page: Page) => Promise<void>,
  path = "/"
): Promise<void> {
  if (browser === undefined || server === undefined) {
    throw new Error("kept elements browser harness did not start")
  }
  const page = await browser.newPage()
  try {
    await page.goto(`http://127.0.0.1:${server.port}${path}`)
    await page.locator("#log").waitFor({ state: "attached" })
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

const focused = (page: Page) =>
  page.evaluate(() => {
    const active = document.activeElement
    return active?.id || active?.className || active?.tagName
  })

test("a render keeps focus, a press in progress and scrolling", async () => {
  await withPage(async (page) => {
    await page.locator("#scroll").evaluate((element) => {
      element.scrollTop = 50
    })
    await page.locator("#click").click()
    await logged(page, "click;")
    expect(await focused(page)).toBe("click")

    await page.locator("#enter").focus()
    await page.keyboard.press("Enter")
    await logged(page, "click;down;enter;")

    // The render between the press and the release changes the label.
    const box = (await page.locator("#press").boundingBox())!
    await page.mouse.move(box.x + 5, box.y + 5)
    await page.mouse.down()
    await logged(page, "click;down;enter;press;")
    await page.mouse.up()
    await logged(page, "click;down;enter;press;release;")

    await page.locator(".plain").focus()
    await page.keyboard.press("x")
    await logged(page, "click;down;enter;press;release;key;")
    expect(await focused(page)).toBe("plain")
    expect(
      await page.locator("#scroll").evaluate((element) => element.scrollTop)
    ).toBe(50)
  })
}, 60_000)

test("a render shows what the program writes and leaves the rest", async () => {
  await withPage(async (page) => {
    await page.locator(".draft").fill("draft")
    await page.locator(".note").fill("note")
    await page.locator(".agreed").check()
    await page.locator(".free").check()
    expect(await page.locator(".written").inputValue()).toBe("b")
    await page.locator(".written").selectOption("a")
    await page.locator(".chosen").selectOption("b")
    await page.locator(".free-details").evaluate((element) => {
      element.setAttribute("open", "")
    })
    await page.locator(".shut").evaluate((element) => {
      element.setAttribute("open", "")
    })
    await page.locator("#click").click()
    await logged(page, "click;")
    expect(
      await page.evaluate(() => {
        const at = <Found extends Element>(selector: string) =>
          document.querySelector<Found>(selector)!
        return {
          draft: at<HTMLInputElement>(".draft").value,
          note: at<HTMLTextAreaElement>(".note").value,
          agreed: at<HTMLInputElement>(".agreed").checked,
          free: at<HTMLInputElement>(".free").checked,
          written: at<HTMLSelectElement>(".written").value,
          chosen: at<HTMLSelectElement>(".chosen").value,
          freeDetails: at<HTMLDetailsElement>(".free-details").open,
          shut: at<HTMLDetailsElement>(".shut").open,
        }
      })
    ).toEqual({
      draft: "",
      note: "note",
      agreed: false,
      free: true,
      written: "b",
      chosen: "b",
      freeDetails: true,
      shut: false,
    })

    // An update that refuses the input puts the written value back.
    await page.locator(".refused").fill("changed")
    await logged(page, "click;refused;")
    expect(await page.locator(".refused").inputValue()).toBe("fixed")

    await page.locator(".name").fill("name")
    await page.locator("#sent").click()
    await logged(page, "click;refused;sent;")
    expect(await page.locator(".name").inputValue()).toBe("")
    expect(await page.content()).not.toContain("data-ssrg-written")
  })
}, 60_000)

test("hydration selects the written option before any render", async () => {
  await withPage(async (page) => {
    serverHtml = await page.locator("#app").evaluate((element) => {
      const copy = element.cloneNode(true) as Element
      for (const child of copy.querySelectorAll("*")) {
        for (const { name } of [...child.attributes]) {
          if (name.startsWith("data-ssrg-")) child.removeAttribute(name)
        }
      }
      return copy.innerHTML
    })
  })
  await withPage(async (page) => {
    await page.waitForFunction(
      () => document.querySelector("#click[data-ssrg-event-click]") !== null
    )
    expect(await page.locator(".written").inputValue()).toBe("b")
    expect(await page.locator(".chosen").inputValue()).toBe("a")
    await page.locator("#click").click()
    await logged(page, "click;")
    expect(await page.locator(".written").inputValue()).toBe("b")
  }, "/hydrated")
}, 60_000)

test("a row follows its key, and another id is another element", async () => {
  await withPage(async (page) => {
    const rows = () =>
      page
        .locator("li input")
        .evaluateAll((inputs) =>
          inputs.map(
            (input) => `${input.id}=${(input as HTMLInputElement).value}`
          )
        )
    await page.locator("#row-a").fill("one")
    await page.locator("#row-b").fill("two")
    // Without a click, so that the focus stays in the row.
    const dispatch = (id: string) =>
      page.locator(id).evaluate((element) => (element as HTMLElement).click())
    await dispatch("#grow")
    await page.locator("#row-new").waitFor()
    expect(await rows()).toEqual(["row-new=", "row-a=one", "row-b=two"])
    expect(await focused(page)).toBe("row-b")
    await dispatch("#shuffle")
    await page.locator("#row-new").waitFor({ state: "detached" })
    expect(await rows()).toEqual(["row-b=two", "row-a=one"])
    expect(await focused(page)).toBe("row-b")

    await page.locator("#first").fill("first")
    await dispatch("#next")
    await page.locator("#second").waitFor()
    expect(await page.locator("#second").inputValue()).toBe("")

    // A focused input that a render removes sends no `onBlur` Action.
    expect(await page.locator("#log").textContent()).toBe("")
  })
}, 60_000)

test("children that something else changed are rendered again", async () => {
  await withPage(async (page) => {
    await page.locator("#log").evaluate((element) => {
      element.innerHTML = "<b>translated</b><i>more</i>"
    })
    await page.locator("#click").click()
    await logged(page, "click;")
    expect(await page.locator("#log").innerHTML()).toBe("click;")
  })
}, 60_000)
