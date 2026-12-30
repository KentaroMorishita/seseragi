import { expect, type Page, test } from "@playwright/test"

import { startQuietly } from "./quiet-start-support"

async function blockStorage(page: Page): Promise<void> {
  await page.addInitScript(() => {
    if (window !== window.top) return
    Object.defineProperty(window, "localStorage", {
      get() {
        throw new DOMException("denied", "SecurityError")
      },
    })
  })
}

test("the Playground runs code when the browser refuses storage", async ({
  page,
}) => {
  await blockStorage(page)
  await page.goto("/")
  const notice = page.getByTestId("storage-unavailable")
  await expect(notice).toContainText("コードは保存されません")
  await page.locator(".cm-content").first().click()
  await page.keyboard.press("ControlOrMeta+a")
  await page.keyboard.insertText('pub effect fn main = println "still works"')
  await page.locator("#run-button").click()
  await expect(page.locator("#output")).toContainText("still works", {
    timeout: 20_000,
  })
  await expect(notice).toBeVisible()
  await page.locator("#lang-en-button").click()
  await expect(notice).toContainText("your code is not saved")
})

test("the Tour opens when the browser refuses storage", async ({ page }) => {
  await blockStorage(page)
  await page.goto("/tour/")
  await expect(page.locator(".cm-content").first()).toBeVisible()
})

test("the Tour keeps older progress when it cannot be saved again", async ({
  page,
}) => {
  await startQuietly(page)
  await page.goto("/tour/")
  const lesson = await page.evaluate(() => {
    const stored = localStorage.getItem("seseragi.tour.progress.v2")
    return stored === null ? "" : JSON.parse(stored).currentLessonId
  })
  await page.addInitScript((lesson) => {
    if (window !== window.top) return
    localStorage.clear()
    localStorage.setItem(
      "seseragi.tour.progress.v1",
      JSON.stringify({ currentLessonId: lesson, completedLessonIds: [lesson] })
    )
    Storage.prototype.setItem = () => {
      throw new DOMException("quota", "QuotaExceededError")
    }
  }, lesson)
  await page.goto("/tour/")
  await expect(page.locator(".cm-content").first()).toBeVisible()
  await expect(page.locator("#tour-progress-label")).toHaveText("1 completed")
})
