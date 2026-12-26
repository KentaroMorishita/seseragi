import { describe, expect, test } from "bun:test"
import {
  locationFromHref,
  locationUrl,
  parseQuery,
  parseUrl,
  pathSegments,
  renderQuery,
  renderUrl,
  resolveUrl,
  urlFragment,
} from "../src/navigation"

test("location reads replace only invalid UTF-8 and preserve the URL", () => {
  const href =
    "https://a.test/%FF/%E3%81%82%FF/%E3%81/a%2Fb/%EF%BB%BFa?q=%FF#+%FF%2F%E3%81%82"
  const url = locationUrl(locationFromHref(href))
  expect(pathSegments(url)).toEqual(["�", "あ�", "�", "a/b", "\uFEFFa"])
  expect(urlFragment(url)).toEqual({ tag: "Just", value: "+�/あ" })
  expect(renderUrl(url)).toBe(href)
  expect(parseUrl(href).tag).toBe("Left")
})

describe("navigation percent-encoding UTF-8 validation", () => {
  test("rejects invalid UTF-8 percent sequences in parseUrl and resolveUrl", () => {
    for (const bad of [
      "https://example.com/%FF",
      "https://example.com/#%FF",
      "https://example.com/%C0%AF",
      "https://example.com/%ED%A0%80",
      "https://example.com/%E3%81",
      "https://example.com/%ZZ",
    ]) {
      const parsed = parseUrl(bad)
      expect(parsed.tag).toBe("Left")
      if (parsed.tag === "Left") {
        expect(parsed.value.tag).toBe("InvalidPercentEncoding")
      }
    }

    const base = parseUrl("https://example.com/")
    expect(base.tag).toBe("Right")
    if (base.tag === "Right") {
      const resolved = resolveUrl("/%FF", base.value)
      expect(resolved.tag).toBe("Left")
      if (resolved.tag === "Left") {
        expect(resolved.value).toEqual({
          tag: "InvalidPercentEncoding",
          value: { offset: 1 },
        })
      }
    }
  })

  test("rejects invalid UTF-8 percent sequences in parseQuery", () => {
    const parsed = parseQuery("a=%FF")
    expect(parsed.tag).toBe("Left")
    if (parsed.tag === "Left") {
      expect(parsed.value).toEqual({
        tag: "InvalidPercentEncoding",
        value: { offset: 2 },
      })
    }
  })

  test("reads a current location whose escapes are not UTF-8", () => {
    for (const href of [
      "https://a.test/?q=%82%A0",
      "https://a.test/%FF",
      "https://a.test/#%FF",
    ]) {
      expect(renderUrl(locationUrl(locationFromHref(href)))).toBe(href)
      expect(parseUrl(href).tag).toBe("Left")
    }
    expect(() => locationFromHref("https://a.test/%ZZ")).toThrow(TypeError)
  })

  test("accepts valid UTF-8 percent sequences and decodes cleanly", () => {
    const parsed = parseUrl(
      "https://example.com/%E3%81%82/a%2Fb?k=%E3%81%84#%F0%9F%98%80"
    )
    expect(parsed.tag).toBe("Right")
    if (parsed.tag === "Right") {
      expect(pathSegments(parsed.value)).toEqual(["あ", "a/b"])
      expect(urlFragment(parsed.value)).toEqual({ tag: "Just", value: "😀" })
    }
    const query = parseQuery("k=%E3%81%84")
    expect(query.tag).toBe("Right")
  })
})

test("parseQuery consumes at most one leading question mark", () => {
  for (const input of ["key=v&key=w", "?key=v&key=w", "??key=v&?key=w"]) {
    const parsed = parseQuery(input)
    if (parsed.tag !== "Right") throw new Error("parseQuery")
    expect(renderQuery(parsed.value)).toBe(
      input.startsWith("??") ? "%3Fkey=v&%3Fkey=w" : "key=v&key=w"
    )
  }
})

test("parseQuery counts the optional prefix in percent error offsets", () => {
  for (const input of ["?a=%FF", "?a=%", "?a=%ZZ"]) {
    expect(parseQuery(input)).toEqual({
      tag: "Left",
      value: { tag: "InvalidPercentEncoding", value: { offset: 3 } },
    })
  }
})
