import { readFile } from "node:fs/promises"
import { expect, type Page, test } from "@playwright/test"

import { startQuietly } from "./quiet-start-support"

const key = "seseragi.playground.workspace.schema-1"

async function openWithBrokenData(page: Page, full: boolean): Promise<void> {
  await startQuietly(page)
  await page.addInitScript(
    ([key, full]) => {
      if (window !== window.top) return
      if (full) {
        const setItem = Storage.prototype.setItem
        Storage.prototype.setItem = function (name, value) {
          if (name.endsWith(".unreadable"))
            throw new DOMException("quota", "QuotaExceededError")
          setItem.call(this, name, value)
        }
      }
      if (sessionStorage.getItem("prepared") !== null) return
      sessionStorage.setItem("prepared", "yes")
      localStorage.setItem(key, "{broken")
    },
    [key, full] as const
  )
  await page.goto("/")
}

const saved = (page: Page, name: string) =>
  page.evaluate((name) => localStorage.getItem(name), name)

async function type(page: Page, text: string): Promise<void> {
  await page.locator(".cm-content").first().click()
  await page.keyboard.type(text)
}

test("unreadable saved code survives editing and can be downloaded", async ({
  page,
}) => {
  await openWithBrokenData(page, false)
  const notice = page.getByTestId("unreadable-workspace")
  await expect(notice).toBeVisible()
  await type(page, "edited")
  await expect.poll(() => saved(page, key)).toContain("edited")
  expect(await saved(page, `${key}.unreadable`)).toBe("{broken")

  await page.reload()
  await page.locator("#lang-en-button").click()
  await expect(notice).toContainText("could not be read")
  await expect(notice.getByRole("button", { name: "Discard" })).toBeVisible()
  await page.locator("#lang-ja-button").click()

  const downloading = page.waitForEvent("download")
  await notice.getByRole("button", { name: "ダウンロード" }).click()
  const download = await downloading
  expect(await readFile(await download.path(), "utf8")).toBe("{broken")

  await notice.getByRole("button", { name: "破棄" }).click()
  await expect(notice).toHaveCount(0)
  expect(await saved(page, `${key}.unreadable`)).toBeNull()
  await page.reload()
  await expect(page.locator(".cm-content").first()).toContainText("edited")
  await expect(notice).toHaveCount(0)
})

test("saving waits while unreadable code cannot be set aside", async ({
  page,
}) => {
  await openWithBrokenData(page, true)
  const notice = page.getByTestId("unreadable-workspace")
  await expect(notice).toContainText("保存を止めています")
  await type(page, "edited")
  await expect(page.locator(".cm-content").first()).toContainText("edited")
  expect(await saved(page, key)).toBe("{broken")

  await notice.getByRole("button", { name: "破棄" }).click()
  await expect.poll(() => saved(page, key)).toContain("edited")
})

test("edits to a sample that no longer exists open as the user's own files", async ({
  page,
}) => {
  await startQuietly(page)
  await page.addInitScript((key) => {
    if (window !== window.top || localStorage.getItem(key) !== null) return
    localStorage.setItem(
      key,
      JSON.stringify({
        schema: 1,
        sampleId: "removed-sample",
        sampleHash: "sha256:old",
        edited: true,
        stdin: "",
        workspace: {
          files: [
            { path: "main.ssrg", source: "pub let answer = 42" },
            { path: "mine.ssrg", source: "" },
          ],
          folders: [],
          expandedFolders: [],
          entryFile: "main.ssrg",
          activeFile: "main.ssrg",
          openFiles: ["main.ssrg"],
          dirtyFiles: ["main.ssrg"],
          explorer: { visible: true, width: 280 },
        },
      })
    )
  }, key)
  await page.goto("/")
  await expect(page.locator(".cm-content").first()).toContainText(
    "pub let answer = 42"
  )
  await expect(page.locator('[data-explorer-path="mine.ssrg"]')).toBeVisible()
  await expect(page.getByTestId("unreadable-workspace")).toHaveCount(0)
})
