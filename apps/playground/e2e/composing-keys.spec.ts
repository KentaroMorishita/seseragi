import { expect, type Locator, test } from "@playwright/test"
import { startQuietly } from "./quiet-start-support"

test.beforeEach(async ({ page }) => {
  await startQuietly(page)
})

// 変換を確定する Enter。Safari は、変換が終わったあとに keyCode 229 だけを付けて送る。
async function commitComposition(input: Locator): Promise<void> {
  for (const isComposing of [true, false]) {
    await input.evaluate((element, isComposing) => {
      const event = new KeyboardEvent("keydown", {
        key: "Enter",
        code: "Enter",
        bubbles: true,
        cancelable: true,
        isComposing,
      })
      Object.defineProperty(event, "keyCode", { value: 229 })
      element.dispatchEvent(event)
    }, isComposing)
  }
}

test("the Enter that ends a composition does not open a search result", async ({
  page,
}) => {
  await page.goto("/")
  await page.keyboard.press("ControlOrMeta+K")
  const input = page.locator("#search-input")
  await input.fill("FizzBuzz")
  await commitComposition(input)
  await expect(page.locator("#search-dialog")).toBeVisible()
  await input.press("Enter")
  await expect(page.locator("#search-dialog")).toBeHidden()
})

test("the Enter that ends a composition does not move the editor's search", async ({
  page,
}) => {
  await page.goto("/")
  await page.locator(".cm-content").fill("a a a\n")
  await page.locator(".cm-content").press("ControlOrMeta+f")
  const input = page.locator(".cm-search input").first()
  await input.fill("a")
  const count = page.locator(".ssrg-search-count")
  await input.press("Enter")
  await expect(count).toHaveText("1 / 3")
  await commitComposition(input)
  await expect(count).toHaveText("1 / 3")
  await input.press("Enter")
  await expect(count).toHaveText("2 / 3")
})
