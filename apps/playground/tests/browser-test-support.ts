import { type Browser, chromium, webkit } from "playwright"

/** The engines that the DOM behaviour of the runtime is checked with. */
export const testEngines = ["chromium", "webkit"] as const
export type TestEngine = (typeof testEngines)[number]

export async function launchTestBrowser(
  engine: TestEngine = "chromium"
): Promise<Browser> {
  const executablePath =
    engine === "chromium" ? process.env.SESERAGI_TEST_BROWSER_PATH : undefined
  const browser = await (engine === "chromium" ? chromium : webkit)
    .launch(executablePath ? { executablePath } : {})
    .catch((error: unknown) => {
      throw new Error(
        `${engine} did not start. If it is not installed, run: cd apps/playground && bunx playwright install ${engine}`,
        { cause: error }
      )
    })
  console.log(
    `Browser tests: ${executablePath || `Playwright ${engine}`} (${browser.version()})`
  )
  return browser
}

/** Launches every engine. When one does not start, the others are closed. */
export async function launchTestEngines(): Promise<
  ReadonlyMap<TestEngine, Browser>
> {
  const launched = await Promise.allSettled(
    testEngines.map(async (engine) => {
      return [engine, await launchTestBrowser(engine)] as const
    })
  )
  const browsers = new Map<TestEngine, Browser>()
  for (const result of launched) {
    if (result.status === "fulfilled") browsers.set(...result.value)
  }
  for (const result of launched) {
    if (result.status === "rejected") {
      await closeTestEngines(browsers)
      throw result.reason
    }
  }
  return browsers
}

export async function closeTestEngines(
  browsers: ReadonlyMap<TestEngine, Browser>
): Promise<void> {
  await Promise.all([...browsers.values()].map((browser) => browser.close()))
}
