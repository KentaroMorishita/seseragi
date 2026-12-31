import { expect, type Page, test } from "@playwright/test"
import { startQuietly } from "./quiet-start-support"

// 初めて開いたときの案内（最初の例の自動実行など）は first-example.spec.ts で確かめる
test.beforeEach(async ({ page }) => {
  await startQuietly(page)
})

const unformatted = 'pub effect fn main=println "1"\n'
const formatted = 'pub effect fn main = println "1"\n'

async function sourceText(page: Page): Promise<string> {
  return (await page.locator(".cm-content .cm-line").allTextContents()).join(
    "\n"
  )
}

// Tour のエディターは、先頭の行に行番号の印を置く。印が出たあとに fill を使うと、
// ブラウザーが印の行を残し、本文の前に空の行が入る。そのため、キー操作で置き換える。
async function replaceSource(page: Page, text: string): Promise<void> {
  const editor = page.locator(".cm-content")
  await editor.focus()
  await editor.press("ControlOrMeta+a")
  await page.keyboard.insertText(text)
  await expect.poll(() => sourceText(page)).toBe(text)
}

async function selectMain(page: Page): Promise<void> {
  const editor = page.locator(".cm-content")
  await editor.focus()
  await editor.press("ControlOrMeta+Home")
  for (let index = 0; index < 14; index++) await editor.press("ArrowRight")
  for (let index = 0; index < 4; index++) await editor.press("Shift+ArrowRight")
  await expect
    .poll(() => page.evaluate(() => getSelection()?.toString()))
    .toBe("main")
}

for (const surface of ["Playground", "Tour"] as const) {
  test(`${surface} formats selected text without losing its editor`, async ({
    page,
  }) => {
    const errors: string[] = []
    page.on("pageerror", (error) => errors.push(error.message))
    const tour = surface === "Tour"
    await page.goto(tour ? "/tour/?lesson=01-hello-world" : "/")
    if (tour) await expect(page.locator(".cm-line-pin").first()).toBeAttached()
    await replaceSource(page, unformatted)
    await selectMain(page)
    await page
      .locator(tour ? "#tour-format-button" : "#format-source-button")
      .click()
    await expect.poll(() => sourceText(page)).toBe(formatted)

    await page.locator(".cm-content").press("ControlOrMeta+z")
    await expect.poll(() => sourceText(page)).toBe(unformatted)
    await expect
      .poll(() => page.evaluate(() => getSelection()?.toString()))
      .toBe("main")
    // Playwright uses the character's case even when Shift is held.
    await page.locator(".cm-content").press("ControlOrMeta+Shift+Z")
    await expect.poll(() => sourceText(page)).toBe(formatted)
    await page.locator(tour ? "#tour-run-button" : "#run-button").click()
    await expect(
      page.locator(tour ? "#tour-status-text" : "#status-text")
    ).toHaveText("Completed")
    await expect(page.locator(tour ? "#tour-output" : "#output")).toHaveText(
      "1"
    )
    expect(errors).toEqual([])
  })
}

test("Tour changes lesson after an interior text selection", async ({
  page,
}) => {
  const errors: string[] = []
  page.on("pageerror", (error) => errors.push(error.message))
  await page.goto("/tour/?lesson=01-hello-world")
  await expect(page.locator(".cm-line-pin").first()).toBeAttached()
  await replaceSource(page, unformatted)
  await selectMain(page)
  await page.locator("#tour-next-button").click()
  await expect(page).not.toHaveURL(/lesson=01-hello-world$/)
  await expect(page.locator("#tour-status-text")).toHaveText("Analysis ready")
  expect(await sourceText(page)).not.toBe(unformatted)
  await page.locator("#tour-run-button").click()
  await expect(page.locator("#tour-status-text")).toHaveText("Completed")
  expect(errors).toEqual([])
})

test("diagnostic navigation can be followed by Format and another edit", async ({
  page,
}) => {
  const errors: string[] = []
  page.on("pageerror", (error) => errors.push(error.message))
  await page.goto("/")
  await page.locator(".cm-content").fill("pub effect fn main=missing\n")
  await page.locator("#run-button").click()
  await expect(page.locator("#status-text")).toContainText("problem")
  await page.locator("#output button").first().click()
  await expect
    .poll(() => page.evaluate(() => getSelection()?.toString()))
    .toBe("missing")
  await page.locator("#format-source-button").click()
  await expect
    .poll(() => sourceText(page))
    .toBe("pub effect fn main = missing\n")
  await page.locator(".cm-content").fill(formatted)
  await page.locator("#run-button").click()
  await expect(page.locator("#status-text")).toHaveText("Completed")
  await expect(page.locator("#output")).toHaveText("1")
  expect(errors).toEqual([])
})

test("shared CRLF source selects the marked identifier", async ({ page }) => {
  const source = "// 🦀\r\npub effect fn main = missing\r\n"
  await page.goto(`/?source=${encodeURIComponent(source)}`)
  await page.locator("#run-button").click()
  await expect(page.locator("#status-text")).toContainText("problem")
  await expect(page.locator(".cm-lintRange-error").first()).toHaveText(
    "missing"
  )
  await page.locator("#output button").first().click()
  await expect
    .poll(() => page.evaluate(() => getSelection()?.toString()))
    .toBe("missing")
})
