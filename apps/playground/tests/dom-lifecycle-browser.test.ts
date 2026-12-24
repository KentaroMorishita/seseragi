import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { createConnection } from "node:net"
import { tmpdir } from "node:os"
import { dirname, resolve } from "node:path"
import { fileURLToPath } from "node:url"
import type { Browser, Page } from "playwright"
import {
  closeTestEngines,
  launchTestEngines,
  type TestEngine,
  testEngines,
} from "./browser-test-support"
import { ensureSeseragiCli, runCommand } from "./cli-test-support"
import { startFixtureServer } from "./fixture-server-support"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..")
let browsers: ReadonlyMap<TestEngine, Browser> = new Map()
let lifecycleJavascript = ""

function probeFixtureListener(port: number): Promise<string> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: "127.0.0.1", port })
    const finish = (result: string) => {
      socket.destroy()
      resolve(result)
    }
    socket.once("connect", () => finish("connected"))
    socket.once("error", (error) => finish(error.message))
    socket.setTimeout(2_000, () => finish("timeout"))
  })
}

beforeAll(async () => {
  const build = await Bun.build({
    entrypoints: [
      resolve(root, "runtime/ts/fixtures/dom-lifecycle-browser/main.ts"),
    ],
    target: "browser",
    format: "esm",
    minify: false,
  })
  expect(build.success).toBe(true)
  const output = build.outputs[0]
  if (output === undefined) throw new Error("missing lifecycle browser bundle")
  lifecycleJavascript = await output.text()
  browsers = await launchTestEngines()
}, 60_000)

afterAll(async () => {
  await closeTestEngines(browsers)
}, 60_000)

for (const engine of testEngines) {
  test(
    `owns mount, hydration, coarse updates, cancellation, and cleanup in ${engine}`,
    () => ownsMounts(engine),
    30_000
  )
}

async function ownsMounts(engine: TestEngine): Promise<void> {
  const browser = browsers.get(engine)
  if (browser === undefined) {
    throw new Error("browser lifecycle harness did not start")
  }
  const page = await browser.newPage()
  page.setDefaultTimeout(15_000)
  page.setDefaultNavigationTimeout(15_000)
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(request) {
      const pathname = new URL(request.url).pathname
      if (pathname === "/main.js") {
        return new Response(lifecycleJavascript, {
          headers: { "content-type": "text/javascript; charset=utf-8" },
        })
      }
      return new Response(
        '<!doctype html><html><body><script type="module" src="/main.js"></script></body></html>',
        { headers: { "content-type": "text/html; charset=utf-8" } }
      )
    },
  })
  try {
    const port = server.port
    if (
      typeof port !== "number" ||
      !Number.isInteger(port) ||
      port < 1 ||
      port > 65_535
    ) {
      throw new Error(`invalid DOM lifecycle server port: ${port}`)
    }
    const lifecycleOrigin = `http://127.0.0.1:${port}`
    const ready = await fetch(lifecycleOrigin, {
      signal: AbortSignal.timeout(5_000),
    })
    expect(ready.status).toBe(200)
    await ready.text()
    const errors: string[] = []
    let rejectPageError: ((error: Error) => void) | undefined
    const pageError = new Promise<never>((_resolve, reject) => {
      rejectPageError = reject
    })
    page.on("pageerror", (error) => {
      errors.push(error.message)
      rejectPageError?.(error)
    })
    page.on("console", (message) => {
      if (message.type() === "error") errors.push(message.text())
    })
    await page.goto(lifecycleOrigin)
    await Promise.race([
      page.waitForFunction(
        () => document.documentElement.dataset.domLifecycle === "complete"
      ),
      pageError,
    ])
    expect(errors).toEqual([])
    expect(
      await page.evaluate(
        () =>
          (
            window as typeof window & {
              readonly domLifecycleResult?: unknown
            }
          ).domLifecycleResult
      )
    ).toEqual({
      changeSnapshots: [
        { value: "changed", checked: { tag: "Nothing" } },
        { value: "42", checked: { tag: "Nothing" } },
        { value: "changed", checked: { tag: "Just", value: true } },
        { value: "changed", checked: { tag: "Just", value: true } },
        { value: "changed", checked: { tag: "Nothing" } },
        { value: "changed", checked: { tag: "Nothing" } },
      ],
      strictMismatchPath: [0, 0],
      dispatched: 1,
      duplicateTargetRejected: true,
      coarseUpdateRendered: true,
      hydrationPreservedIdentity: true,
      replacementPreservedAncestor: true,
      reactiveLeafIsolation: true,
      reactiveRegionIsolation: true,
      reactiveRegionCleanup: true,
      reactiveTransactionStable: true,
      reactiveDistinctSkippedWrite: true,
      reactiveHydrationPreservedIdentity: true,
      reactiveUnmountStoppedUpdates: true,
      keyedRegionHydrationPreservedIdentity: true,
      keyedRegionPreservedIdentity: true,
      keyedRegionFocusSelection: true,
      keyedRegionBoundedMutations: true,
      keyedRegionCleanup: true,
      keyedRegionDiagnostics: true,
      keyedSvgNamespacePreserved: true,
      typedBindingPreservedHydrationIdentity: true,
      typedBindingValuesUpdated: true,
      typedBindingMissingRefRejected: true,
      typedBindingKindMismatchRejected: true,
      cancellationReleasedTarget: true,
      targetRemoval: "DomTargetRemoved",
      scopeEndReleasedTarget: [true, true, true],
      unmountDuringDispatch: {
        outside: ["start go", "success", "released", "scope ended"],
        dispatch: ["start go", "success", "released", "scope ended"],
        release: ["start go", "finished", "success", "released", "scope ended"],
        acquire: ["start go", "success", "released", "scope ended"],
      },
      keyedFocus: {
        remove: "bc true typed 1 3",
        insert: "abc true typed 1 3",
        swap: "ba true typed 1 3",
        reverse: "dcba true typed 1 3",
        replace: "xby true typed 1 3",
        last: "cab true typed 1 3",
      },
      keyedControls: {
        unchanged: ["typed", "typed", false, "one"],
        changed: ["next", "next", true, "two"],
        cleared: ["", "", false, "one"],
        composition: ["composing", "later"],
      },
      observationEnds: ["disconnected", "success", "defect"],
    })

    // A drag goes on while the row that captured the pointer changes place.
    const row = await page.locator("#drag-b").boundingBox()
    if (row === null) throw new Error("missing the row to drag")
    await page.mouse.move(row.x + 5, row.y + 5)
    await page.mouse.down()
    await page.evaluate(() =>
      (
        window as typeof window & {
          readonly domLifecycleDrag: { swap: () => Promise<unknown> }
        }
      ).domLifecycleDrag.swap()
    )
    await page.mouse.move(row.x + 300, row.y + 300)
    await page.mouse.move(row.x + 310, row.y + 300)
    await page.mouse.up()
    expect(
      await page.evaluate(
        () =>
          (
            window as typeof window & {
              readonly domLifecycleDrag: { log: readonly string[] }
            }
          ).domLifecycleDrag.log
      )
    ).toEqual(["move", "down", "move", "up"])

    // A pointer released outside the mount is no longer active.
    const press = await page.locator("#press").boundingBox()
    if (press === null) throw new Error("missing the element to press")
    const inside = [press.x + 5, press.y + 5] as const
    await page.mouse.move(...inside)
    await page.mouse.down()
    await page.mouse.move(press.x + 300, press.y + 300)
    await page.mouse.up()
    await page.mouse.move(...inside)
    await page.mouse.down()
    await page.mouse.up()
    expect(
      await page.evaluate(
        () =>
          (
            window as typeof window & {
              readonly domLifecyclePointers: readonly string[]
            }
          ).domLifecyclePointers
      )
    ).toEqual(["move 0", "down 1", "move 0", "down 1", "up 0"])
  } finally {
    try {
      await page.close()
    } finally {
      await server.stop(true)
    }
  }
}

test("runs promoted DOM lifecycle fixtures through the CLI web product route", async () => {
  const browser = browsers.get("chromium")
  if (browser === undefined) throw new Error("browser harness did not start")
  let currentStage = "prepare"
  const mark = (stage: string) => {
    currentStage = stage
    console.log(`DOM lifecycle: ${stage}`)
  }
  const pages: Page[] = []
  const pageErrors: string[] = []
  const failedRequests: string[] = []
  const fixtureBrowser = browser
  const openPage = async () => {
    const page = await fixtureBrowser.newPage()
    pages.push(page)
    page.setDefaultTimeout(15_000)
    page.setDefaultNavigationTimeout(15_000)
    page.on("pageerror", (error) => pageErrors.push(error.message))
    page.on("requestfailed", (request) => {
      failedRequests.push(
        `${request.url()}: ${request.failure()?.errorText ?? "unknown"}`
      )
    })
    return page
  }
  mark("start")
  const directory = await mkdtemp(resolve(tmpdir(), "seseragi-dom-fixtures-"))
  const fixtureRoots = {
    hydration: resolve(
      root,
      "examples/spec/fixtures/projects/dom-hydration-mismatch"
    ),
    signal: resolve(
      root,
      "examples/spec/fixtures/projects/dom-signal-lifecycle"
    ),
    reactive: resolve(
      root,
      "examples/spec/fixtures/projects/dom-reactive-bindings"
    ),
  }
  const outputs = {
    hydration: resolve(directory, "hydration"),
    signal: resolve(directory, "signal"),
    reactive: resolve(directory, "reactive"),
  }
  let fixtureServer: Awaited<ReturnType<typeof startFixtureServer>> | undefined
  let expectedFixturePort: number | undefined
  try {
    mark("build CLI")
    const cli = await ensureSeseragiCli()
    mark("build hydration, signal, and reactive fixtures")
    await runCommand([
      cli,
      "build",
      fixtureRoots.hydration,
      "--out-dir",
      outputs.hydration,
    ])
    await runCommand([
      cli,
      "build",
      fixtureRoots.signal,
      "--out-dir",
      outputs.signal,
    ])
    await runCommand([
      cli,
      "build",
      fixtureRoots.reactive,
      "--out-dir",
      outputs.reactive,
    ])
    const hydrationIndex = (
      await readFile(resolve(outputs.hydration, "index.html"), "utf8")
    ).replace('<div id="app"></div>', '<div id="app"><p>server</p></div>')
    const signalIndex = await readFile(
      resolve(outputs.signal, "index.html"),
      "utf8"
    )
    const reactiveIndex = await readFile(
      resolve(outputs.reactive, "index.html"),
      "utf8"
    )
    const indexes = {
      hydration: hydrationIndex,
      signal: signalIndex,
      reactive: reactiveIndex,
    }
    const configuration = resolve(directory, "fixture-server.json")
    await writeFile(configuration, JSON.stringify({ outputs, indexes }))
    fixtureServer = await startFixtureServer(configuration)

    const fixturePort = fixtureServer.port
    expect(Number.isInteger(fixturePort)).toBe(true)
    expect(fixturePort).toBeGreaterThan(0)
    expect(fixturePort).toBeLessThan(65_536)
    expectedFixturePort = fixturePort
    const fixtureOrigin = `http://127.0.0.1:${fixturePort}`

    mark("hydration new page")
    const hydrationPage = await openPage()
    const hydrationErrors: string[] = []
    hydrationPage.on("pageerror", (error) =>
      hydrationErrors.push(error.message)
    )
    mark("hydration navigation")
    expect((await fixtureServer.status()).port).toBe(fixturePort)
    await hydrationPage.goto(`${fixtureOrigin}/hydration/`)
    await hydrationPage.waitForFunction(
      () => document.documentElement.dataset.seseragiStatus === "completed"
    )
    expect(await hydrationPage.locator("#app").innerHTML()).toBe(
      "<p>server</p>"
    )
    expect(hydrationErrors).toEqual([])
    mark("hydration complete")
    await hydrationPage.close()
    expect((await fixtureServer.status()).port).toBe(fixturePort)

    mark("signal new page")
    const signalPage = await openPage()
    const signalErrors: string[] = []
    signalPage.on("pageerror", (error) => signalErrors.push(error.message))
    mark("signal navigation")
    expect((await fixtureServer.status()).port).toBe(fixturePort)
    await signalPage.goto(`${fixtureOrigin}/signal/`)
    await signalPage.locator("#count").waitFor()
    await signalPage.locator("#increment").click()
    await signalPage.waitForFunction(
      () => document.querySelector("#count")?.textContent === "1"
    )
    await signalPage.locator("#stop").click()
    await signalPage.waitForFunction(
      () =>
        document.documentElement.dataset.seseragiStatus === "completed" &&
        document.querySelector("#app")?.childNodes.length === 0
    )
    expect(signalErrors).toEqual([])
    mark("signal complete")
    await signalPage.close()
    expect((await fixtureServer.status()).port).toBe(fixturePort)

    mark("reactive new page")
    const reactivePage = await openPage()
    const reactiveErrors: string[] = []
    reactivePage.on("pageerror", (error) => reactiveErrors.push(error.message))
    mark("reactive navigation")
    expect((await fixtureServer.status()).port).toBe(fixturePort)
    await reactivePage.goto(`${fixtureOrigin}/reactive/`)
    await reactivePage.locator("#count").waitFor()
    await reactivePage.evaluate(() => {
      const state = window as typeof window & {
        reactiveStatic?: Element | null
        reactiveRegion?: Element | null
        reactiveAlpha?: Element | null
        reactiveBeta?: Element | null
        reactiveRegionMutations?: MutationRecord[]
        reactiveRegionObserver?: MutationObserver
        reactivePointerId?: number
      }
      state.reactiveStatic = document.querySelector("#static")
      state.reactiveRegion = document.querySelector("#region")
      state.reactiveAlpha = document.querySelector("#region-alpha")
      state.reactiveBeta = document.querySelector("#region-beta")
      state.reactiveAlpha?.addEventListener("pointerdown", (event) => {
        state.reactivePointerId = (event as PointerEvent).pointerId
      })
      state.reactiveRegionMutations = []
      state.reactiveRegionObserver = new MutationObserver((records) => {
        state.reactiveRegionMutations?.push(...records)
      })
      state.reactiveRegionObserver.observe(state.reactiveRegion!, {
        childList: true,
      })
      const input = document.querySelector<HTMLInputElement>("#controlled")
      if (input === null) throw new Error("missing controlled input")
      input.focus()
      input.value = "日本"
      input.setSelectionRange(1, 1)
      input.dispatchEvent(
        new CompositionEvent("compositionstart", { bubbles: true })
      )
      input.dispatchEvent(
        new InputEvent("input", {
          bubbles: true,
          data: "日本",
          inputType: "insertCompositionText",
          isComposing: true,
        })
      )
    })
    mark("reactive increment")
    await reactivePage.locator("#increment").dispatchEvent("click")
    await reactivePage.waitForFunction(
      () => document.querySelector("#count")?.textContent === "1"
    )
    expect(await reactivePage.locator("#controlled").inputValue()).toBe("日本")
    expect(await reactivePage.locator("#count").getAttribute("title")).toBe("1")
    expect(await reactivePage.locator("#controlled-check").isChecked()).toBe(
      true
    )
    mark("reactive composition end")
    await reactivePage.locator("#controlled").dispatchEvent("compositionend")
    await reactivePage.waitForFunction(
      () =>
        document.querySelector("#count")?.textContent === "2" &&
        (document.querySelector("#controlled") as HTMLInputElement | null)
          ?.value === "2"
    )
    expect(
      await reactivePage.locator("#controlled").evaluate((element) => {
        const input = element as HTMLInputElement
        return {
          focused: document.activeElement === input,
          selectionStart: input.selectionStart,
          selectionEnd: input.selectionEnd,
        }
      })
    ).toEqual({ focused: true, selectionStart: 1, selectionEnd: 1 })
    mark("reactive pointer begin")
    await reactivePage.locator("#region-alpha").hover()
    await reactivePage.mouse.down()
    await reactivePage.waitForFunction(() => {
      const pointerId = (
        window as typeof window & { reactivePointerId?: number }
      ).reactivePointerId
      return (
        pointerId !== undefined &&
        document.querySelector("#region-alpha")?.hasPointerCapture(pointerId)
      )
    })
    await reactivePage.evaluate(() => {
      document.querySelector<HTMLButtonElement>("#toggle")?.click()
    })
    await reactivePage.waitForFunction(
      () => document.querySelector("#region-gamma") !== null
    )
    expect(
      await reactivePage.evaluate(() => {
        const state = window as typeof window & {
          reactiveStatic?: Element | null
          reactiveRegion?: Element | null
          reactiveAlpha?: Element | null
          reactiveBeta?: Element | null
          reactivePointerId?: number
        }
        return (
          state.reactiveStatic === document.querySelector("#static") &&
          state.reactiveRegion === document.querySelector("#region") &&
          state.reactiveAlpha === document.querySelector("#region-alpha") &&
          state.reactiveBeta === document.querySelector("#region-beta") &&
          state.reactivePointerId !== undefined &&
          (state.reactiveAlpha as Element).hasPointerCapture(
            state.reactivePointerId
          ) &&
          [...document.querySelectorAll("#region > button")]
            .map((element) => element.id)
            .join(",") === "region-beta,region-gamma,region-alpha"
        )
      })
    ).toBe(true)
    mark("reactive pointer/reorder complete")
    await reactivePage.mouse.up()
    expect(
      await reactivePage
        .locator("#styled")
        .evaluate((element) =>
          getComputedStyle(element).getPropertyValue("color")
        )
    ).toBe("rgb(0, 0, 255)")
    mark("reactive beta click")
    await reactivePage.locator("#region-beta").click()
    await reactivePage.waitForFunction(
      () => document.querySelector("#count")?.textContent === "12"
    )
    mark("reactive toggle")
    await reactivePage.locator("#toggle").click()
    await reactivePage.waitForFunction(
      () => document.querySelector("#region-gamma") === null
    )
    expect(
      await reactivePage.evaluate(() => {
        const state = window as typeof window & {
          reactiveAlpha?: Element | null
          reactiveBeta?: Element | null
          reactiveRegionMutations?: MutationRecord[]
          reactiveRegionObserver?: MutationObserver
        }
        state.reactiveRegionObserver?.disconnect()
        const alpha = state.reactiveAlpha
        const beta = state.reactiveBeta
        const mutations = state.reactiveRegionMutations ?? []
        return (
          alpha === document.querySelector("#region-alpha") &&
          beta === document.querySelector("#region-beta") &&
          [...document.querySelectorAll("#region > button")]
            .map((element) => element.id)
            .join(",") === "region-alpha,region-beta" &&
          mutations.length > 0 &&
          mutations.length <= 8 &&
          !mutations.some(
            (record) =>
              alpha !== null &&
              beta !== null &&
              [...record.removedNodes].includes(alpha) &&
              [...record.removedNodes].includes(beta)
          )
        )
      })
    ).toBe(true)
    mark("reactive stop")
    await reactivePage.locator("#stop").click()
    await reactivePage.waitForFunction(
      () =>
        document.documentElement.dataset.seseragiStatus === "completed" &&
        document.querySelector("#app")?.childNodes.length === 0
    )
    expect(reactiveErrors).toEqual([])
    mark("reactive complete")
    await reactivePage.close()
    expect((await fixtureServer.status()).port).toBe(fixturePort)
  } catch (error) {
    const state = await fixtureServer?.status().catch(() => undefined)
    const listener = {
      expectedPort: expectedFixturePort ?? null,
      actualPort: state?.port ?? null,
      pendingRequests: state?.pendingRequests ?? null,
      pendingWebSockets: state?.pendingWebSockets ?? null,
      worker: fixtureServer?.diagnostics(),
      tcp:
        expectedFixturePort === undefined
          ? "not started"
          : await probeFixtureListener(expectedFixturePort),
    }
    throw new Error(
      `DOM lifecycle fixture failed during ${currentStage}; listener: ${JSON.stringify(listener)}; page errors: ${JSON.stringify(pageErrors)}; failed requests: ${JSON.stringify(failedRequests)}`,
      { cause: error }
    )
  } finally {
    try {
      await Promise.all(
        pages.filter((page) => !page.isClosed()).map((page) => page.close())
      )
    } finally {
      mark("cleanup server")
      try {
        await fixtureServer?.stop()
        mark("cleanup server complete")
      } finally {
        await rm(directory, { recursive: true, force: true })
      }
    }
  }
}, 120_000)
