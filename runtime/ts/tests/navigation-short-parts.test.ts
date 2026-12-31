import { expect, test } from "bun:test"
import {
  parseQuery,
  parseUrl,
  pathSegments,
  queryEntries,
  type Url,
  urlFragment,
  urlOrigin,
  urlQuery,
} from "../src/navigation"

const url = (text: string): Url => {
  const parsed = parseUrl(text)
  if (parsed.tag !== "Right") throw new Error(`invalid URL ${text}`)
  return parsed.value
}

// The parts are copied out of the URL. The way to copy depends on the length.
test("parts of a large URL keep their text at every length", () => {
  const padding = "x".repeat(65536)
  for (const length of [0, 1, 2, 13, 256, 257, 5000]) {
    const part = "a".repeat(length)
    for (const [encoded, decoded] of [
      [part, part],
      [`${part}%E3%81%82%F0%9F%99%82`, `${part}あ🙂`],
    ] as const) {
      expect(
        pathSegments(url(`https://a.test/${encoded}/${padding}/`))
      ).toEqual([decoded, padding, ""])
      expect(urlFragment(url(`https://a.test/${padding}#${encoded}`))).toEqual(
        encoded === "" ? { tag: "Nothing" } : { tag: "Just", value: decoded }
      )
      const query = `${encoded}=${encoded}&pad=${padding}&${encoded}=2`
      const entries = [
        [decoded, decoded],
        ["pad", padding],
        [decoded, "2"],
      ]
      expect(queryEntries(urlQuery(url(`https://a.test/?${query}`)))).toEqual(
        entries as never
      )
      const parsed = parseQuery(query)
      expect(parsed.tag).toBe("Right")
      if (parsed.tag === "Right") {
        expect(queryEntries(parsed.value)).toEqual(entries as never)
      }
    }
  }
  expect(urlOrigin(url(`https://a-long-host.test:8443/${padding}`))).toBe(
    "https://a-long-host.test:8443"
  )
})
