import { expect, test } from "@playwright/test"

import { startQuietly } from "./quiet-start-support"

test("Explorer restores legacy drive names and rejects new ones", async ({
  page,
}) => {
  await startQuietly(page)
  await page.addInitScript(() => {
    if (window !== window.top) return
    const key = "seseragi.playground.workspace.schema-1"
    if (localStorage.getItem(key) !== null) return
    const path = "C:main.ssrg"
    localStorage.setItem(
      key,
      JSON.stringify({
        schema: 1,
        sampleId: "playground-blank",
        sampleHash: "workspace:blank-v1",
        applicationId: "saved-app",
        stdin: "",
        workspace: {
          files: [{ path, source: "pub let answer = 42" }],
          folders: [],
          expandedFolders: [],
          entryFile: path,
          activeFile: path,
          openFiles: [path],
          dirtyFiles: [path],
          explorer: { visible: true, width: 280 },
        },
      })
    )
  })
  await page.goto("/")
  const notice = page
    .locator(".workspace-notice")
    .filter({ hasText: "C:main.ssrg → _C:main.ssrg" })
  await expect(notice).toBeVisible()
  await page.reload()
  await expect(
    page.locator('[data-explorer-path="_C:main.ssrg"]')
  ).toBeVisible()
  await expect(notice).toHaveCount(0)
  for (const [kind, name] of [
    ["file", "d:main.ssrg"],
    ["folder", "C:"],
  ] as const) {
    await page.locator(`#explorer-new-${kind}`).click()
    const input = page.locator(".explorer-name-input")
    await input.fill(name)
    await input.press("Enter")
    await expect(page.locator("#explorer-message")).toContainText("relative")
    await expect(input).toHaveValue(name)
    await input.press("Escape")
  }
})
