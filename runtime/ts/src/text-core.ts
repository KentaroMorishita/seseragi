const encoder = new TextEncoder()
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
const SHORT_COPY_LIMIT = 256
const shortCopyBuffer: number[] = []

export function utf8Width(point: number): number {
  return point <= 0x7f ? 1 : point <= 0x7ff ? 2 : point <= 0xffff ? 3 : 4
}

/**
 * A copy of a string that the host may have cut from a larger one, such as a
 * component of a URL.
 */
export function copyString(text: string): string {
  return copySubstring(`${text} `, 0, text.length)
}

/** A returned substring must not keep a larger input string alive, even across chained slices. */
export function copySubstring(
  text: string,
  start: number,
  end: number
): string {
  const length = end - start
  if (length <= 0) return ""
  if (start === 0 && end === text.length) return text
  if (length === 1) return String.fromCharCode(text.charCodeAt(start))
  if (length <= SHORT_COPY_LIMIT) {
    shortCopyBuffer.length = length
    for (let index = 0; index < length; index++) {
      shortCopyBuffer[index] = text.charCodeAt(start + index)
    }
    return String.fromCharCode(...shortCopyBuffer)
  }
  return decoder.decode(encoder.encode(text.slice(start, end)))
}

export function stringFromPoints(points: readonly number[]): string {
  if (points.length === 0) return ""
  if (points.length <= 1024) return String.fromCodePoint(...points)
  const chunks: string[] = []
  // Bounded argument lists, including adversarially long combining sequences.
  for (let index = 0; index < points.length; index += 1024) {
    chunks.push(String.fromCodePoint(...points.slice(index, index + 1024)))
  }
  return chunks.join("")
}
