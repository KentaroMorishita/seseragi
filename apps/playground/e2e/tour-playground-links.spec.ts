import { expect, test } from "@playwright/test"

test("opens the edited Tour lesson code in Playground free-writing mode", async ({
  page,
}) => {
  await page.goto("/tour/?lesson=01-hello-world")
  await expect(page.locator("#tour-status-text")).toHaveText("Analysis ready", {
    timeout: 60_000,
  })

  const tourEditor = page.locator("#tour-editor .cm-content")
  await tourEditor.click()
  await page.keyboard.press("End")
  await page.keyboard.type(" // from-tour")
  await expect(tourEditor).toContainText("// from-tour")

  await page.locator("#tour-open-playground-button").click()
  await expect(page).toHaveURL(/\/\?(source|workspace)=/u)
  await expect(page.locator("#status-text")).toHaveText("Analysis ready", {
    timeout: 60_000,
  })
  await expect(page.locator("#editor .cm-content")).toContainText(
    "// from-tour"
  )
  await expect(page.locator("#auto-run-note")).toBeHidden()
  await expect(page.locator("#try-next")).toBeHidden()
})

test("shows chapter examples on the final lesson of a chapter and opens them in Playground", async ({
  page,
}) => {
  // 章の途中のレッスンでは表示しない
  await page.goto("/tour/?lesson=01-hello-world")
  await expect(page.locator("#tour-chapter-examples")).toBeHidden()

  // 章の最後のレッスンでは Next カードの下に関連例を表示する
  await page.goto("/tour/?lesson=if-expression")
  const section = page.locator("#tour-chapter-examples")
  await expect(section).toBeVisible()
  await expect(section.locator("h2")).toHaveText("この章の考え方を使った例")
  const fizzbuzzLink = section.locator('[data-chapter-example="fizzbuzz"]')
  await expect(fizzbuzzLink).toBeVisible()

  await fizzbuzzLink.click()
  await expect(page).toHaveURL(/\/$/u)
  await expect(page.locator("#current-sample-title")).toContainText("FizzBuzz")
})

for (const target of ["Tour", "Playground"]) {
  test(`one Back returns from ${target} after repeated text runs`, async ({
    page,
  }) => {
    test.setTimeout(150_000)
    const ready = { timeout: 60_000 }
    const lesson = "/tour/?lesson=01-hello-world"
    await page.route("/before-tour", (route) =>
      route.fulfill({
        contentType: "text/html",
        body: `<a href="${lesson}">Tour</a>`,
      })
    )
    await page.goto("/before-tour")
    await page.getByRole("link", { name: "Tour" }).click()
    await expect(page.locator("#tour-status-text")).toHaveText(
      "Analysis ready",
      ready
    )
    if (target === "Playground") {
      await page.locator("#tour-open-playground-button").click()
      await expect(page.locator("#status-text")).toHaveText(
        "Analysis ready",
        ready
      )
    }
    const prefix = target === "Tour" ? "#tour-" : "#"
    for (let run = 0; run < 2; run++) {
      await page.locator(`${prefix}run-button`).click()
      await expect(page.locator(`${prefix}status-text`)).toHaveText(
        "Completed",
        ready
      )
      await expect(page.locator(`${prefix}output`)).toContainText(
        "Hello, Seseragi!"
      )
    }
    const session = await page.context().newCDPSession(page)
    for (const type of ["mousePressed", "mouseReleased"] as const) {
      await session.send("Input.dispatchMouseEvent", {
        type,
        x: 150,
        y: 150,
        button: "back",
        buttons: type === "mousePressed" ? 8 : 0,
        clickCount: 1,
      })
    }
    await expect(page).toHaveURL(target === "Tour" ? "/before-tour" : lesson)
  })
}
