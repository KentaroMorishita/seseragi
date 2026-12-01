const encoder = new TextEncoder()
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
const DETACH_SOURCE_THRESHOLD = 4096

export function utf8Width(point: number): number {
  return point <= 0x7f ? 1 : point <= 0x7ff ? 2 : point <= 0xffff ? 3 : 4
}

export function detachString(text: string): string {
  return text.length === 0 ? "" : decoder.decode(encoder.encode(text))
}

/** A returned small substring must not keep a large input string alive. */
export function copySubstring(
  text: string,
  start: number,
  end: number
): string {
  if (start === end) return ""
  if (start === 0 && end === text.length) return text
  const slice = text.slice(start, end)
  if (
    text.length <= DETACH_SOURCE_THRESHOLD ||
    (end - start) * 2 >= text.length
  ) {
    return slice
  }
  return detachString(slice)
}

export function stringFromPoints(points: readonly number[]): string {
  const chunks: string[] = []
  // Bounded argument lists, including adversarially long combining sequences.
  for (let index = 0; index < points.length; index += 1024) {
    chunks.push(String.fromCodePoint(...points.slice(index, index + 1024)))
  }
  return chunks.join("")
}
