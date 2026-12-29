import { describe, expect, test } from "bun:test"
import * as http from "../src/http-client"
import * as navigation from "../src/navigation"

describe("HTTP client URL parsing and header operations", () => {
  test("only folds ASCII letters when looking up or removing headers", () => {
    const result = http.setHeader("X-Key", "v", http.emptyHeaders)
    if (result.tag !== "Right") throw new Error("setHeader")
    const headers = result.value
    expect(http.headerValues("X-Key", headers)).toEqual([])
    expect(http.removeHeader("X-Key", headers)).toBe(headers)
    expect(http.headerValues("X-KEY", headers)).toEqual(["v"])
    expect(http.removeHeader("X-KEY", headers)).toEqual([])
  })

  test("parseUrl validates ASCII, percent escapes, scheme, userinfo, and fragment", () => {
    const ok = http.parseUrl(
      "https://example.com/a%2fb%20c?x=1%2a#".slice(0, -1)
    )
    expect(ok).toEqual({
      tag: "Right",
      value: "https://example.com/a%2Fb%20c?x=1%2A",
    })

    const plain = http.parseUrl("http://localhost:8080/health")
    expect(plain).toEqual({
      tag: "Right",
      value: "http://localhost:8080/health",
    })

    expect(http.parseUrl("https://example.com/雪")).toEqual({
      tag: "Left",
      value: http.InvalidHttpUrl({ offset: 20 }),
    })
    expect(http.parseUrl("https://example.com/%2g")).toEqual({
      tag: "Left",
      value: http.InvalidHttpUrl({ offset: 20 }),
    })
    expect(http.parseUrl("https://example.com/%2")).toEqual({
      tag: "Left",
      value: http.InvalidHttpUrl({ offset: 20 }),
    })
    expect(http.parseUrl("ftp://example.com/file")).toEqual({
      tag: "Left",
      value: http.UnsupportedHttpScheme("ftp"),
    })
    expect(http.parseUrl("https://user:pass@example.com/")).toEqual({
      tag: "Left",
      value: http.HttpUrlContainsUserInfo,
    })
    expect(http.parseUrl("https://example.com/#top")).toEqual({
      tag: "Left",
      value: http.HttpUrlContainsFragment,
    })
    // An empty fragment, user name or password still counts.
    for (const text of ["https://example.com/#", "https://example.com/?#"]) {
      expect(http.parseUrl(text)).toEqual({
        tag: "Left",
        value: http.HttpUrlContainsFragment,
      })
    }
    for (const text of [
      "https://@example.com/",
      "https://:@example.com/",
      "https:@example.com/",
      "https:\\\\@example.com/",
    ]) {
      expect(http.parseUrl(text)).toEqual({
        tag: "Left",
        value: http.HttpUrlContainsUserInfo,
      })
    }
    expect(http.parseUrl("https://example.com/a@b?c=@#".slice(0, -1))).toEqual({
      tag: "Right",
      value: "https://example.com/a@b?c=@",
    })
  })

  test("navigation parseUrl and resolveUrl reject an empty userinfo", () => {
    for (const text of ["https://@example.com/", "https://:@example.com/"]) {
      expect(navigation.parseUrl(text)).toEqual({
        tag: "Left",
        value: navigation.UrlContainsUserInfo,
      })
    }
    const base = navigation.parseUrl("https://example.com/a/b")
    if (base.tag !== "Right") throw new Error("base URL")
    expect(navigation.resolveUrl("//@other.com/", base.value)).toEqual({
      tag: "Left",
      value: navigation.UrlContainsUserInfo,
    })
    // Another scheme always has an authority.
    expect(navigation.resolveUrl("http:@other.com/", base.value)).toEqual({
      tag: "Left",
      value: navigation.UrlContainsUserInfo,
    })
    expect(navigation.resolveUrl("https:\\\\@other.com/", base.value)).toEqual({
      tag: "Left",
      value: navigation.UrlContainsUserInfo,
    })
    // With the base's scheme or none, fewer than two slashes start a path.
    for (const [reference, href] of [
      ["https:c@d", "https://example.com/a/c@d"],
      ["https:/@x", "https://example.com/@x"],
      ["/@x", "https://example.com/@x"],
      ["@x", "https://example.com/a/@x"],
    ]) {
      const resolved = navigation.resolveUrl(reference!, base.value)
      if (resolved.tag !== "Right") throw new Error(reference)
      expect(navigation.renderUrl(resolved.value)).toBe(href!)
    }
  })

  test("customMethod accepts uppercase HTTP tokens and rejects lowercase or invalid tokens", () => {
    expect(http.customMethod("PURGE")).toEqual({
      tag: "Right",
      value: "PURGE",
    })
    expect(http.customMethod("M-SEARCH")).toEqual({
      tag: "Right",
      value: "M-SEARCH",
    })
    expect(http.customMethod("get")).toEqual({
      tag: "Left",
      value: http.InvalidHttpMethod("get"),
    })
    expect(http.customMethod("")).toEqual({
      tag: "Left",
      value: http.InvalidHttpMethod(""),
    })
    expect(http.customMethod("BAD METHOD")).toEqual({
      tag: "Left",
      value: http.InvalidHttpMethod("BAD METHOD"),
    })
  })

  test("header operations preserve order, immutability, and scalar error offsets", () => {
    const h1 = http.appendHeader("X-Custom", "one", http.emptyHeaders)
    expect(h1.tag).toBe("Right")
    if (h1.tag !== "Right") return
    const h2 = http.appendHeader("Accept", "text/plain", h1.value)
    expect(h2.tag).toBe("Right")
    if (h2.tag !== "Right") return
    const h3 = http.appendHeader("x-custom", "two", h2.value)
    expect(h3.tag).toBe("Right")
    if (h3.tag !== "Right") return

    expect(Object.isFrozen(h3.value)).toBe(true)
    expect(Object.isFrozen(h3.value[0])).toBe(true)
    expect(http.headerValues("X-CUSTOM", h3.value)).toEqual(["one", "two"])
    expect(http.headerValues("missing", h3.value)).toEqual([])

    // setHeader replaces at first occurrence and drops later duplicates.
    const replaced = http.setHeader("X-Custom", "replaced", h3.value)
    expect(replaced.tag).toBe("Right")
    if (replaced.tag !== "Right") return
    expect(http.headerEntries(replaced.value)).toEqual([
      ["x-custom", "replaced"],
      ["accept", "text/plain"],
    ])

    // removeHeader returns the original reference when no header matches.
    expect(http.removeHeader("nonexistent", replaced.value)).toBe(
      replaced.value
    )
    const removed = http.removeHeader("X-Custom", replaced.value)
    expect(http.headerEntries(removed)).toEqual([["accept", "text/plain"]])

    // Validation errors preserve exact scalar offsets for control chars, non-Latin-1, and astral scalars.
    expect(http.appendHeader("Host", "example.com", http.emptyHeaders)).toEqual(
      {
        tag: "Left",
        value: http.ManagedHttpHeader("host"),
      }
    )
    expect(http.appendHeader(":method", "GET", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.ManagedHttpHeader(":method"),
    })
    expect(http.appendHeader(":PATH", "/", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.ManagedHttpHeader(":path"),
    })
    expect(http.appendHeader(":", "v", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderName(":"),
    })
    expect(http.appendHeader("a:b", "v", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderName("a:b"),
    })
    expect(http.appendHeader(":bad name", "v", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderName(":bad name"),
    })
    expect(http.appendHeader("Bad Name", "v", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderName("Bad Name"),
    })
    expect(http.appendHeader("X-Test", "ab\nc", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderValue({ name: "x-test", offset: 2 }),
    })
    expect(http.appendHeader("X-Test", "ab雪", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderValue({ name: "x-test", offset: 2 }),
    })
    expect(http.appendHeader("X-Test", "ab👍", http.emptyHeaders)).toEqual({
      tag: "Left",
      value: http.InvalidHeaderValue({ name: "x-test", offset: 2 }),
    })
  })
})
