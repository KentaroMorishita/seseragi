import { expect, test } from "@playwright/test"

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    if (window === window.top) localStorage.clear()
  })
})

for (const width of [390, 1440]) {
  test(`cycles Tab and Shift+Tab across visible Tour map buttons at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 844 })
    await page.goto("/tour/index.html?lesson=01-hello-world")

    const menuButton = page.locator("#tour-menu-button")
    const closeButton = page.locator("#tour-menu-close-button")
    const navigation = page.locator("#tour-navigation")
    const chapters = page.locator("#tour-chapters")

    await menuButton.click()
    await expect(navigation).toHaveAttribute("data-mobile-open", "true")
    await expect(closeButton).toBeFocused()

    const visibleButtons = async () =>
      chapters.evaluate((root) =>
        [...root.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")]
          .filter((button) => button.closest("[hidden]") === null)
          .map((button) => button.textContent?.trim() ?? "")
      )

    const collapsedButtons = await visibleButtons()
    const collapsedLastLabel = collapsedButtons.at(-1)!
    await page.keyboard.press("Shift+Tab")
    await expect(page.locator(":focus")).toContainText(collapsedLastLabel)
    await expect
      .poll(() =>
        navigation.evaluate((el) => el.contains(document.activeElement))
      )
      .toBe(true)

    await page.keyboard.press("Tab")
    await expect(closeButton).toBeFocused()

    const lastToggle = chapters.locator(".tour-category-toggle").last()
    await lastToggle.click()
    const expandedButtons = await visibleButtons()
    expect(expandedButtons.length).toBeGreaterThan(collapsedButtons.length)
    const expandedLastLabel = expandedButtons.at(-1)!

    await closeButton.focus()
    await page.keyboard.press("Shift+Tab")
    await expect(page.locator(":focus")).toContainText(expandedLastLabel)
    await page.keyboard.press("Tab")
    await expect(closeButton).toBeFocused()

    await page.keyboard.press("Escape")
    await expect(navigation).toHaveAttribute("data-mobile-open", "false")
    await expect(menuButton).toBeFocused()
  })
}
