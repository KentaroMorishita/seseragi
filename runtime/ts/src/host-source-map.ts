/** Reads source maps that a host package ships next to its JavaScript. */

export type SourcePosition = Readonly<{
  /** The URL of the original file. */
  url: string
  /** The text of the original file, when the package has it. */
  text: string | undefined
  /** One-based. */
  line: number
}>

type ReadSource = (url: string) => string | undefined
type SourceMap = Readonly<{
  version?: unknown
  sections?: ReadonlyArray<{
    offset: { line: number; column: number }
    map: SourceMap
  }>
  sources?: unknown
  sourcesContent?: unknown
  sourceRoot?: unknown
  mappings?: unknown
}>
type Mapped = Readonly<{ source: string; content: unknown; line: number }>

const digits =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

/**
 * The original position of a one-based line and column of generated code.
 * `undefined` means that the code names no map, or that the map leaves the
 * position out. A map that is missing or broken throws.
 *
 * Only a `data:` URL and files for which `allowed` holds are read.
 */
export function originalPosition(
  code: string,
  url: string,
  line: number,
  column: number,
  readSource: ReadSource,
  allowed: (url: string) => boolean
): SourcePosition | undefined {
  const reference = [
    ...code.matchAll(/^[ \t]*\/\/[#@] sourceMappingURL=(\S+)[ \t]*$/gm),
  ].at(-1)?.[1]
  if (reference === undefined) return undefined
  const inline = reference.startsWith("data:")
  const mapUrl = inline ? fileUrl(url) : resolve(reference, fileUrl(url))
  if (!inline && !allowed(mapUrl)) throw new Error("source map outside package")
  const text = inline ? dataText(reference) : readSource(mapUrl)
  if (text === undefined) throw new Error("source map is missing")
  const mapped = lookup(JSON.parse(text), line - 1, column - 1)
  if (mapped === undefined) return undefined
  const source = resolve(mapped.source, mapUrl)
  if (!allowed(source)) throw new Error("source outside package")
  return {
    url: source,
    text:
      typeof mapped.content === "string" ? mapped.content : readSource(source),
    line: mapped.line + 1,
  }
}

function fileUrl(url: string): string {
  if (/^[a-z][a-z\d+.-]+:/i.test(url)) return url
  const path = url.replaceAll("\\", "/").split("/").map(encodeURIComponent)
  const joined = path.join("/").replace(/^([a-z])%3A/i, "$1:")
  return `file://${joined.startsWith("/") ? "" : "/"}${joined}`
}

function resolve(reference: string, base: string): string {
  if (/^(?:[a-z][a-z\d+.-]*:|[\\/])/i.test(reference))
    throw new Error("source map reference is not relative")
  return new URL(reference, base).href
}

function dataText(url: string): string {
  const match = /^data:application\/json([^,]*),(.*)$/.exec(url)
  if (match === null) throw new Error("source map data is not JSON")
  const data = match[2] ?? ""
  if (!match[1]?.endsWith(";base64")) return decodeURIComponent(data)
  const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0))
  return new TextDecoder("utf-8", { fatal: true }).decode(bytes)
}

function lookup(
  map: SourceMap | null,
  line: number,
  column: number
): Mapped | undefined {
  if (map?.version !== 3) throw new Error("source map version is not 3")
  if (map.sections !== undefined) {
    const section = map.sections
      .filter(
        ({ offset }) =>
          offset.line < line ||
          (offset.line === line && offset.column <= column)
      )
      .at(-1)
    if (section === undefined) return undefined
    const { offset } = section
    return lookup(
      section.map,
      line - offset.line,
      line === offset.line ? column - offset.column : column
    )
  }
  const { mappings, sources, sourcesContent, sourceRoot } = map
  if (typeof mappings !== "string" || !Array.isArray(sources))
    throw new Error("source map is invalid")
  const found = segment(mappings, line, column)
  if (found === undefined) return undefined
  const source: unknown = sources[found.source]
  if (source === null) return undefined
  if (typeof source !== "string") throw new Error("source map is invalid")
  return {
    source:
      typeof sourceRoot === "string" && sourceRoot !== ""
        ? `${sourceRoot.replace(/\/$/, "")}/${source}`
        : source,
    content: Array.isArray(sourcesContent)
      ? sourcesContent[found.source]
      : undefined,
    line: found.line,
  }
}

/** The last segment of the line that starts at the column or before it. */
function segment(
  mappings: string,
  line: number,
  column: number
): Readonly<{ source: number; line: number }> | undefined {
  let source = 0
  let original = 0
  let found: { source: number; line: number } | undefined
  for (const [row, text] of mappings.split(";").entries()) {
    if (row > line) break
    let generated = 0
    for (const part of text.split(",")) {
      if (part === "") continue
      const values = decode(part)
      generated += values[0] as number
      if (values.length > 1) {
        source += values[1] as number
        original += values[2] as number
      }
      if (row === line && generated <= column)
        found = values.length > 1 ? { source, line: original } : undefined
    }
  }
  return found
}

function decode(text: string): number[] {
  const values: number[] = []
  let value = 0
  let shift = 0
  for (const character of text) {
    const digit = digits.indexOf(character)
    if (digit < 0 || shift > 30) throw new Error("source map is invalid")
    value += (digit & 31) * 2 ** shift
    if (digit & 32) shift += 5
    else {
      values.push(value % 2 ? -Math.floor(value / 2) : value / 2)
      value = 0
      shift = 0
    }
  }
  if (shift !== 0 || ![1, 4, 5].includes(values.length))
    throw new Error("source map is invalid")
  return values
}
