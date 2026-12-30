import { expect, type Page, test } from "@playwright/test"
import { startQuietly } from "./quiet-start-support"

// 解析を予約し直した後に届いた、古いコンパイルと整形の結果は画面に反映しない。
// WASM の配信を止めておき、応答を待つ間の操作を決まった順番で行う。

type SourceFile = Readonly<{ path: string; source: string }>

async function openWhileCompilerLoads(
  page: Page,
  files: readonly SourceFile[]
): Promise<() => void> {
  await startQuietly(page)
  await page.addInitScript(
    (seed) => {
      if (window !== window.top) return
      localStorage.setItem(
        "seseragi.playground.workspace.schema-1",
        JSON.stringify(seed)
      )
    },
    {
      schema: 1,
      sampleId: "playground-blank",
      sampleHash: "workspace:blank-v1",
      stdin: "",
      workspace: {
        files,
        folders: [],
        dirtyFiles: [],
        entryFile: "main.ssrg",
        activeFile: "main.ssrg",
        openFiles: files.map(({ path }) => path),
        expandedFolders: [],
        explorer: { visible: true, width: 280 },
      },
    }
  )
  let release = () => {}
  const released = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route(/\.wasm(\?|$)/u, async (route) => {
    await released
    await route.continue()
  })
  await page.goto("/")
  await expect(page.locator("#active-file-name")).toHaveText("main.ssrg")
  return release
}

async function selectTab(page: Page, path: string): Promise<void> {
  await page.getByRole("tab", { name: path }).click()
  await expect(page.locator("#active-file-name")).toHaveText(path)
}

const status = (page: Page) => page.locator("#status-text")
const output = (page: Page) => page.locator("#output")
const run = (page: Page) => page.locator("#run-button")
const source = (page: Page) => page.locator(".cm-content")

const program = (text: string): SourceFile => ({
  path: "main.ssrg",
  source: `pub effect fn main = println "${text}"`,
})
const other: SourceFile = { path: "b.ssrg", source: "let y = 2\n" }

async function startRun(page: Page): Promise<void> {
  await run(page).click()
  await expect(output(page)).toHaveText("Compiling…")
}

async function expectCancelledRun(page: Page, text: string): Promise<void> {
  await expect(run(page)).toBeEnabled()
  await expect(output(page)).not.toContainText("Compiling…")
  await expect(status(page)).toHaveText("Analysis ready", { timeout: 60_000 })
  // 古い実行が続いていれば、この間に出力が変わる。
  await page.waitForTimeout(1_500)
  await expect(status(page)).toHaveText("Analysis ready")
  await expect(output(page)).not.toContainText(text)
  await expect(output(page)).not.toContainText("Compiling…")

  await run(page).click()
  await expect(output(page)).toHaveText(text, { timeout: 60_000 })
}

test("a run without other actions completes after the compiler loads", async ({
  page,
}) => {
  const release = await openWhileCompilerLoads(page, [program("PLAIN"), other])
  await startRun(page)
  release()
  await expect(output(page)).toHaveText("PLAIN", { timeout: 60_000 })
  await expect(status(page)).toHaveText("Completed")
})

test("a tab round trip drops the earlier compile", async ({ page }) => {
  const release = await openWhileCompilerLoads(page, [program("TRIP"), other])
  await startRun(page)
  await selectTab(page, "b.ssrg")
  await selectTab(page, "main.ssrg")
  release()
  await expectCancelledRun(page, "TRIP")
})

test("a tab round trip drops a compile that would fail", async ({ page }) => {
  // 実行できる main がないので、コンパイルは診断を返す。
  const release = await openWhileCompilerLoads(page, [
    { path: "main.ssrg", source: "let x = 1\n" },
    other,
  ])
  await startRun(page)
  await selectTab(page, "b.ssrg")
  await selectTab(page, "main.ssrg")
  await expect(run(page)).toBeEnabled()
  await expect(output(page)).not.toContainText("Compiling…")
  release()
  await expect(status(page)).toHaveText("1 problem", { timeout: 60_000 })
})

test("an edit that is undone clears the compile progress", async ({ page }) => {
  const release = await openWhileCompilerLoads(page, [program("EDIT")])
  await startRun(page)
  await source(page).click()
  await page.keyboard.press("End")
  await page.keyboard.type("x")
  await page.keyboard.press("ControlOrMeta+z")
  release()
  await expectCancelledRun(page, "EDIT")
})

test("adding a text file clears the compile progress", async ({ page }) => {
  const release = await openWhileCompilerLoads(page, [program("TEXT")])
  await startRun(page)
  await page.locator("#explorer-new-file").click()
  await page.keyboard.type("empty.txt")
  await page.keyboard.press("Enter")
  await expect(page.locator("#active-file-name")).toHaveText("empty.txt")
  await expect(output(page)).not.toContainText("Compiling…")
  release()
  await run(page).click()
  await expect(output(page)).toHaveText("TEXT", { timeout: 60_000 })
})

const unformatted: SourceFile = {
  path: "main.ssrg",
  source: 'pub effect fn main=println "FORMAT"',
}

test("Format applies when nothing else happens", async ({ page }) => {
  const release = await openWhileCompilerLoads(page, [unformatted, other])
  await page.locator("#format-source-button").click()
  release()
  await expect(source(page)).toContainText("main = println", {
    timeout: 60_000,
  })
})

for (const back of [true, false]) {
  test(`Format is dropped after a ${back ? "tab round trip" : "tab switch"}`, async ({
    page,
  }) => {
    const release = await openWhileCompilerLoads(page, [unformatted, other])
    await page.locator("#format-source-button").click()
    await expect(status(page)).toHaveText("Formatting…")
    await selectTab(page, "b.ssrg")
    if (back) await selectTab(page, "main.ssrg")
    release()
    await expect(status(page)).toHaveText("Analysis ready", { timeout: 60_000 })
    await page.waitForTimeout(1_000)
    await expect(status(page)).toHaveText("Analysis ready")
    if (!back) await selectTab(page, "main.ssrg")
    await expect(source(page)).toHaveText(unformatted.source)
  })
}
