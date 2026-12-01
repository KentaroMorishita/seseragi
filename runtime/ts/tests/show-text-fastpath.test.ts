import { describe, expect, test } from "bun:test"
import { Cons, Empty } from "../src/list"
import {
  arrayDebug,
  arrayShow,
  bigIntDebug,
  bigIntShow,
  boolDebug,
  boolShow,
  charDebug,
  charShow,
  displayDepthLimit,
  floatDebug,
  floatShow,
  intDebug,
  intShow,
  listDebug,
  listShow,
  maybeDebug,
  maybeShow,
  nonEmptyListDebug,
  nonEmptyListShow,
  renderDebug,
  renderShow,
  stringDebug,
  stringShow,
  unitDebug,
  unitShow,
} from "../src/show"
import { Just, Nothing } from "../src/sum"
import * as text from "../src/text"

describe("Show and Debug compact fast paths", () => {
  test("primitives match renderShow and renderDebug compact layout", () => {
    expect(stringShow.show("hello\nworld")).toBe(
      renderShow(stringShow, "hello\nworld", { layout: "compact" })
    )
    expect(stringDebug.debug('hello\n"world"')).toBe(
      renderDebug(stringDebug, 'hello\n"world"', { layout: "compact" })
    )
    for (const value of [0, 42, -7]) {
      expect(intShow.show(value)).toBe(
        renderShow(intShow, value, { layout: "compact" })
      )
      expect(intDebug.debug(value)).toBe(
        renderDebug(intDebug, value, { layout: "compact" })
      )
    }
    for (const value of [0n, 12345678901234567890n, -99n]) {
      expect(bigIntShow.show(value)).toBe(
        renderShow(bigIntShow, value, { layout: "compact" })
      )
      expect(bigIntDebug.debug(value)).toBe(
        renderDebug(bigIntDebug, value, { layout: "compact" })
      )
    }
    for (const value of [0, -0, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(floatShow.show(value)).toBe(
        renderShow(floatShow, value, { layout: "compact" })
      )
      expect(floatDebug.debug(value)).toBe(
        renderDebug(floatDebug, value, { layout: "compact" })
      )
    }
    for (const value of [true, false]) {
      expect(boolShow.show(value)).toBe(
        renderShow(boolShow, value, { layout: "compact" })
      )
      expect(boolDebug.debug(value)).toBe(
        renderDebug(boolDebug, value, { layout: "compact" })
      )
    }
    expect(unitShow.show(undefined)).toBe(
      renderShow(unitShow, undefined, { layout: "compact" })
    )
    expect(unitDebug.debug(undefined)).toBe(
      renderDebug(unitDebug, undefined, { layout: "compact" })
    )
    expect(charShow.show("👍")).toBe(
      renderShow(charShow, "👍", { layout: "compact" })
    )
    expect(charDebug.debug("'")).toBe(
      renderDebug(charDebug, "'", { layout: "compact" })
    )
  })

  test("arrays, lists, and non-empty lists match document rendering", () => {
    const arrInt = arrayShow(intShow)
    const arrIntDbg = arrayDebug(intDebug)
    for (const sample of [[], [1], [-1, 0, 2, 3]]) {
      expect(arrInt.show(sample)).toBe(
        renderShow(arrInt, sample, { layout: "compact" })
      )
      expect(arrIntDbg.debug(sample)).toBe(
        renderDebug(arrIntDbg, sample, { layout: "compact" })
      )
    }

    const arrMaybe = arrayShow(maybeShow(intShow))
    const arrMaybeDbg = arrayDebug(maybeDebug(intDebug))
    const maybeItems = [Nothing, Just(-5), Just(10)]
    expect(arrMaybe.show(maybeItems)).toBe(
      renderShow(arrMaybe, maybeItems, { layout: "compact" })
    )
    expect(arrMaybeDbg.debug(maybeItems)).toBe(
      renderDebug(arrMaybeDbg, maybeItems, { layout: "compact" })
    )

    const listInt = listShow(intShow)
    const listIntDbg = listDebug(intDebug)
    const listSample = Cons(1, Cons(-2, Cons(3, Empty)))
    expect(listInt.show(Empty)).toBe("`[]")
    expect(listInt.show(Empty)).toBe(
      renderShow(listInt, Empty, { layout: "compact" })
    )
    expect(listInt.show(listSample)).toBe("`[1, -2, 3]")
    expect(listInt.show(listSample)).toBe(
      renderShow(listInt, listSample, { layout: "compact" })
    )
    expect(listIntDbg.debug(listSample)).toBe(
      renderDebug(listIntDbg, listSample, { layout: "compact" })
    )

    const nelInt = nonEmptyListShow(intShow)
    const nelIntDbg = nonEmptyListDebug(intDebug)
    const nelSample = {
      tag: "NonEmpty" as const,
      head: 1,
      tail: Cons(2, Empty),
    }
    expect(nelInt.show(nelSample)).toBe("`[1, 2]")
    expect(nelInt.show(nelSample)).toBe(
      renderShow(nelInt, nelSample, { layout: "compact" })
    )
    expect(nelIntDbg.debug(nelSample)).toBe(
      renderDebug(nelIntDbg, nelSample, { layout: "compact" })
    )

    expect(renderShow(arrInt, [1, 2], { layout: "multiline" })).toBe(
      "[\n  1,\n  2\n]"
    )
  })

  test("nested containers respect displayDepthLimit identically to document rendering", () => {
    type Deep = readonly Deep[]
    const deepShow: ReturnType<typeof arrayShow<Deep>> = arrayShow({
      show: (value: Deep) => deepShow.show(value),
      document: (value: Deep) => deepShow.document!(value),
    })
    let nested: Deep = []
    for (let depth = 0; depth < displayDepthLimit + 5; depth += 1) {
      nested = [nested]
    }
    const viaShow = deepShow.show(nested)
    const viaDocument = renderShow(deepShow, nested, { layout: "compact" })
    expect(viaShow).toBe(viaDocument)
    expect(viaShow).toContain("…")
  })
})

describe("text lengthBytes, contains, replace, and replaceAll fast paths", () => {
  test("lengthBytes handles ASCII, BMP, astral scalars, and lone surrogates", () => {
    expect(text.lengthBytes("")).toBe(0)
    expect(text.lengthBytes("hello")).toBe(5)
    expect(text.lengthBytes("é")).toBe(2)
    expect(text.lengthBytes("あ")).toBe(3)
    expect(text.lengthBytes("👍")).toBe(4)
    expect(text.lengthBytes("Aéあ👍")).toBe(10)
    expect(text.lengthBytes("\ud800")).toBe(3)
    expect(text.lengthBytes("\ud800a")).toBe(4)
    expect(text.lengthBytes("\udc00")).toBe(3)
  })

  test("replace, replaceAll, and contains handle short, empty, overlapping, and long needles", () => {
    expect(text.contains("abc", "zzabczz")).toBe(true)
    expect(text.contains("abd", "zzabczz")).toBe(false)
    expect(text.contains("", "abc")).toBe(true)

    expect(text.replace("a", "bb", "abacadaeaf")).toBe("bbbacadaeaf")
    expect(text.replace("z", "bb", "abacadaeaf")).toBe("abacadaeaf")
    expect(text.replace("", "!", "abc")).toBe("!abc")
    expect(text.replaceAll("a", "bb", "abacadaeaf")).toBe("bbbbbcbbdbbebbf")
    expect(text.replaceAll("z", "bb", "abacadaeaf")).toBe("abacadaeaf")

    const longNeedle = "a".repeat(80)
    const longText = `x${longNeedle}y${longNeedle}z`
    expect(text.contains(longNeedle, longText)).toBe(true)
    expect(text.replace(longNeedle, "M", longText)).toBe(`xMy${longNeedle}z`)
    expect(text.replaceAll(longNeedle, "M", longText)).toBe("xMyMz")

    const bigText = `${"a".repeat(5000)}END`
    expect(text.replace("a".repeat(5000), "", bigText)).toBe("END")
    expect(text.replaceAll("a", "", bigText)).toBe("END")
  })

  test("lengthScalars, split, lines, words, and trim handle ASCII, Unicode, and long inputs", () => {
    expect(text.lengthScalars("")).toBe(0)
    expect(text.lengthScalars("Aéあ👍")).toBe(4)
    expect(text.lengthScalars("\ud800a\udc00")).toBe(3)

    expect(text.split(",", "a,👍,b")).toEqual(["a", "👍", "b"])
    expect(text.split("", "a👍b")).toEqual(["a", "👍", "b"])
    expect(text.split("aa", "aaaaa")).toEqual(["", "", "a"])
    const longSep = "a".repeat(80)
    expect(text.split(longSep, `x${longSep}y${longSep}z`)).toEqual([
      "x",
      "y",
      "z",
    ])

    expect(text.lines("a👍\r\nb\rc\nd\u0085e\u2028f\u2029g")).toEqual([
      "a👍",
      "b",
      "c",
      "d",
      "e",
      "f",
      "g",
    ])
    expect(text.words(" \t\u0085👍\u3000世界\ufeff \r\n")).toEqual([
      "👍",
      "世界\ufeff",
    ])
    expect(text.trim(" \u0085\u3000👍\u2003")).toBe("👍")
    expect(text.trimStart("\u0085\u3000a ")).toBe("a ")
    expect(text.trimEnd(" a\u3000\u0085")).toBe(" a")
    expect(text.trim(" \t\r\n\u3000")).toBe("")

    const padded = `${" ".repeat(5000)}ok${" ".repeat(5000)}`
    expect(text.trim(padded)).toBe("ok")
    expect(text.words(padded)).toEqual(["ok"])
  })

  test("toLower, toUpper, and caseFold handle ASCII, chunked ASCII, astral, and Final_Sigma", () => {
    expect(text.toLower("")).toBe("")
    expect(text.toUpper("")).toBe("")
    expect(text.caseFold("")).toBe("")
    expect(text.toLower("already_lower_123")).toBe("already_lower_123")
    expect(text.toUpper("ALREADY_UPPER_123")).toBe("ALREADY_UPPER_123")
    expect(text.toLower("Hello_World_123")).toBe("hello_world_123")
    expect(text.toUpper("Hello_World_123")).toBe("HELLO_WORLD_123")
    expect(text.caseFold("Hello_World_123")).toBe("hello_world_123")

    const longMixed = "AbCd".repeat(400)
    expect(text.toLower(longMixed)).toBe("abcd".repeat(400))
    expect(text.toUpper(longMixed)).toBe("ABCD".repeat(400))
    expect(text.caseFold(longMixed)).toBe("abcd".repeat(400))

    expect(text.toLower("こんにちは")).toBe("こんにちは")
    expect(text.toUpper("こんにちは_World")).toBe("こんにちは_WORLD")
    expect(text.caseFold("こんにちは_Straße")).toBe("こんにちは_strasse")
    expect(text.toLower("\u{10400}A")).toBe("\u{10428}a")
    expect(text.toUpper("\u{10428}a")).toBe("\u{10400}A")
    expect(text.toLower("ΟΣ ΟΣΑ Σ")).toBe("ος οσα σ")
  })
})
