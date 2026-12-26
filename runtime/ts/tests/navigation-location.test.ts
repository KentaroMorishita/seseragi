import { expect, test } from "bun:test"
import { createBrowserNavigationProvider } from "../src/browser/provider-navigation"
import { createEffectExecution } from "../src/effect"
import * as n from "../src/navigation"
import { createProviderNavigation } from "../src/provider-navigation"

test("browser locations preserve literal percent signs alongside escapes", () => {
  for (const [raw, decoded] of [
    ["%zz%E3%81%82", "%zzあ"],
    ["%%41", "%A"],
    ["%E3%8", "�%8"],
    ["%", "%"],
    ["%zz%2Fa", "%zz/a"],
  ] as const) {
    const href = `https://a.test/${raw}?q=${raw}#${raw}`
    const url = n.locationUrl(n.locationFromHref(href))
    expect(n.pathSegments(url)).toEqual([decoded])
    expect(n.queryValues("q", n.urlQuery(url))).toEqual([decoded])
    expect(n.urlFragment(url)).toEqual({ tag: "Just", value: decoded })
    expect(n.renderUrl(url)).toBe(href)
    for (const result of [
      n.parseUrl(href),
      n.resolveUrl(raw, url),
      n.parseQuery(raw),
    ]) {
      expect(result.tag).toBe("Left")
      if (result.tag === "Left")
        expect(result.value.tag).toBe("InvalidPercentEncoding")
    }
  }
  for (const href of ["ftp://a.test/%", "https://@a.test/%"]) {
    expect(() => n.locationFromHref(href)).toThrow(TypeError)
  }
})

test("a current location with a literal percent sign can be updated and pushed", async () => {
  let href = "https://a.test/%zz/x"
  const navigation = createProviderNavigation({
    provider: "test/navigation#browser",
    service: "std/web/navigation::Navigation",
    entry: createBrowserNavigationProvider({
      currentHref: () => href,
      push: (next) => {
        href = next
      },
      replace: (next) => {
        href = next
      },
      back: () => {},
      forward: () => {},
      listen: () => () => {},
    }),
  })
  const context = createEffectExecution().context
  const current = await navigation.current(context)
  if (current.kind !== "success") throw new Error("current")
  const url = n.locationUrl(current.value)
  expect(n.renderUrl(n.withPathSegments(n.pathSegments(url), url))).toBe(
    "https://a.test/%25zz/x"
  )
  const next = n.resolveUrl("y", url)
  if (next.tag !== "Right") throw new Error("resolveUrl")
  const pushed = await navigation.push(n.withFragment("%", next.value), context)
  expect(pushed.kind).toBe("success")
  expect(href).toBe("https://a.test/%zz/y#%25")
})
