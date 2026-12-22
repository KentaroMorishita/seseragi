import { describe, expect, test } from "bun:test"
import { createBrowserNavigationProvider } from "../src/browser/provider-navigation"
import { createBrowserStorageProvider } from "../src/browser/provider-storage"

describe("browser provider validation (#1987)", () => {
  test("navigation push returns failure when currentHref throws and rejects invalid URL", async () => {
    const throwingNav = createBrowserNavigationProvider({
      currentHref: () => {
        throw new Error("blocked")
      },
      push: () => {},
      replace: () => {},
      back: () => {},
      forward: () => {},
      listen: () => () => {},
    })
    const failed = await throwingNav.push!("https://example.com/next")
    expect(failed).toEqual({
      kind: "failure",
      failure: { tag: "NavigationUnavailable", value: "blocked" },
    })

    const badUrlNav = createBrowserNavigationProvider({
      currentHref: () => "https://example.com/",
      push: () => {},
      replace: () => {},
      back: () => {},
      forward: () => {},
      listen: () => () => {},
    })
    await expect(badUrlNav.push!("not a url")).rejects.toThrow()
  })

  test("storage rejects extra, inherited, and accessor input fields", async () => {
    const storage = createBrowserStorageProvider({
      get: () => null,
      set: () => {},
      remove: () => {},
      clear: () => {},
      keys: () => [],
    })

    expect(await storage.get!({ area: "local", key: "k" })).toEqual({
      kind: "success",
      value: null,
    })
    await expect(
      storage.get!({ area: "local", key: "k", extra: true })
    ).rejects.toThrow(TypeError)

    const inherited = Object.create({ area: "local" })
    inherited.key = "k"
    await expect(storage.get!(inherited)).rejects.toThrow(TypeError)

    await expect(
      storage.set!({ area: "local", key: "k", value: "v", extra: 1 })
    ).rejects.toThrow(TypeError)
  })
})
