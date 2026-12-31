import type { Unit } from "./effect"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

const pathBrand: unique symbol = Symbol("seseragi.path")

export type Path = Readonly<{ readonly [pathBrand]: true }>

export type EmptyPath = Readonly<{ tag: "EmptyPath" }>
export type PathContainsNul = Readonly<{
  tag: "PathContainsNul"
  value: Readonly<{ offset: number }>
}>
export type PathContainsBackslash = Readonly<{
  tag: "PathContainsBackslash"
  value: Readonly<{ offset: number }>
}>
export type InvalidDriveRoot = Readonly<{ tag: "InvalidDriveRoot" }>
export type InvalidUncRoot = Readonly<{ tag: "InvalidUncRoot" }>
export type InvalidPathSegment = Readonly<{
  tag: "InvalidPathSegment"
  value: string
}>
export type AbsoluteChildPath = Readonly<{ tag: "AbsoluteChildPath" }>

export type PathError =
  | EmptyPath
  | PathContainsNul
  | PathContainsBackslash
  | InvalidDriveRoot
  | InvalidUncRoot
  | InvalidPathSegment
  | AbsoluteChildPath

export const EmptyPath: EmptyPath = /* @__PURE__ */ Object.freeze({
  tag: "EmptyPath",
})
export const InvalidDriveRoot: InvalidDriveRoot = /* @__PURE__ */ Object.freeze(
  {
    tag: "InvalidDriveRoot",
  }
)
export const InvalidUncRoot: InvalidUncRoot = /* @__PURE__ */ Object.freeze({
  tag: "InvalidUncRoot",
})
export const AbsoluteChildPath: AbsoluteChildPath =
  /* @__PURE__ */ Object.freeze({
    tag: "AbsoluteChildPath",
  })

export function PathContainsNul(value: {
  readonly offset: number
}): PathContainsNul {
  return Object.freeze({ tag: "PathContainsNul", value: Object.freeze(value) })
}

export function PathContainsBackslash(value: {
  readonly offset: number
}): PathContainsBackslash {
  return Object.freeze({
    tag: "PathContainsBackslash",
    value: Object.freeze(value),
  })
}

export function InvalidPathSegment(value: string): InvalidPathSegment {
  return Object.freeze({ tag: "InvalidPathSegment", value })
}

class PathBox {
  readonly #text: string

  constructor(text: string) {
    this.#text = text
  }

  static text(value: Path): string {
    if (value instanceof PathBox) return value.#text
    throw new TypeError("Path value is invalid")
  }
}

// Detach returned slices without a UTF-8 round trip: parse accepts arbitrary
// UTF-16 code units, including unpaired surrogates. Bound fromCharCode arity.
function copyPathPart(text: string, start: number, end: number): string {
  const units: number[] = []
  let result = ""
  while (start < end) {
    const count = Math.min(1024, end - start)
    units.length = count
    for (let i = 0; i < count; i++) units[i] = text.charCodeAt(start + i)
    result += String.fromCharCode(...units)
    start += count
  }
  return result
}

function pathValue(text: string): Path {
  return Object.freeze(new PathBox(text)) as unknown as Path
}

const CURRENT_PATH: Path = /* @__PURE__ */ pathValue(".")
const POSIX_ROOT_PATH: Path = /* @__PURE__ */ pathValue("/")

function isAsciiLetter(code: number): boolean {
  const lower = code | 32
  return lower >= 0x61 && lower <= 0x7a
}

/**
 * Returns the index in `text` where non-root segments begin:
 * - `0` for relative paths
 * - `1` for POSIX root (`/`)
 * - `3` for drive root (`C:/`)
 * - `s2 + 1` (or `text.length` if no trailing `/`) for UNC root (`//server/share[/]`)
 */
function rootBodyStart(text: string): number {
  const len = text.length
  if (len === 0) return 0
  const c0 = text.charCodeAt(0)
  if (c0 === 0x2f) {
    if (len >= 2 && text.charCodeAt(1) === 0x2f) {
      const s1 = text.indexOf("/", 2)
      const s2 = text.indexOf("/", s1 + 1)
      return s2 < 0 ? len : s2 + 1
    }
    return 1
  }
  if (
    len >= 3 &&
    isAsciiLetter(c0) &&
    text.charCodeAt(1) === 0x3a &&
    text.charCodeAt(2) === 0x2f
  ) {
    return 3
  }
  return 0
}

export function parse(text: string): Either<PathError, Path> {
  const error = validate(text)
  return error === undefined
    ? Right(
        text === "."
          ? CURRENT_PATH
          : text === "/"
            ? POSIX_ROOT_PATH
            : pathValue(text)
      )
    : Left(error)
}

/** Internal trusted constructor used only after a Provider path codec validates. */
export function pathFromProvider(text: string): Path {
  const parsed = parse(text)
  if (parsed.tag === "Left") {
    throw new TypeError(
      `provider returned an invalid portable path: ${parsed.value.tag}`
    )
  }
  return parsed.value
}

export function render(value: Path): string {
  return PathBox.text(value)
}

export function current(_unit?: Unit): Path {
  return CURRENT_PATH
}

export function isAbsolute(value: Path): boolean {
  const text = PathBox.text(value)
  const len = text.length
  if (len === 0) return false
  const c0 = text.charCodeAt(0)
  if (c0 === 0x2f) return true
  return (
    len >= 3 &&
    isAsciiLetter(c0) &&
    text.charCodeAt(1) === 0x3a &&
    text.charCodeAt(2) === 0x2f
  )
}

/** Keeps a `.` in front of a relative path whose first name reads as a drive. */
export function relativePrefix(name: string): "" | "./" {
  return name.charCodeAt(1) === 0x3a && isAsciiLetter(name.charCodeAt(0))
    ? "./"
    : ""
}

export function normalize(value: Path): Path {
  const text = PathBox.text(value)
  const len = text.length
  const bodyStart = rootBodyStart(text)
  const isRelative = bodyStart === 0

  if (bodyStart === len) {
    // Root-only path (`/` or `C:/` or `//server/share` or `//server/share/`).
    if (text.charCodeAt(len - 1) === 0x2f) return value
    return pathValue(`${text}/`)
  }

  if (isRelative && text === ".") return CURRENT_PATH

  // Fast scan: if no empty segments, `.` segments, or collapsible `..` exist,
  // return the existing Path without allocating a segments array or string.
  let clean = true
  let sawNormal = false
  let pos = bodyStart
  while (pos < len) {
    const slash = text.indexOf("/", pos)
    const segEnd = slash < 0 ? len : slash
    const segLen = segEnd - pos
    if (
      segLen === 0 ||
      (segLen === 1 && text.charCodeAt(pos) === 0x2e) ||
      (segLen === 2 &&
        text.charCodeAt(pos) === 0x2e &&
        text.charCodeAt(pos + 1) === 0x2e &&
        (!isRelative || sawNormal))
    ) {
      clean = false
      break
    }
    if (
      !(
        segLen === 2 &&
        text.charCodeAt(pos) === 0x2e &&
        text.charCodeAt(pos + 1) === 0x2e
      )
    ) {
      sawNormal = true
    }
    if (slash < 0) break
    if (slash === len - 1) {
      clean = false
      break
    }
    pos = slash + 1
  }
  if (clean) return value

  const normalized: string[] = []
  pos = bodyStart
  while (pos <= len) {
    const slash = text.indexOf("/", pos)
    const segEnd = slash < 0 ? len : slash
    const segLen = segEnd - pos
    if (segLen > 0) {
      if (segLen === 1 && text.charCodeAt(pos) === 0x2e) {
        // skip "."
      } else if (
        segLen === 2 &&
        text.charCodeAt(pos) === 0x2e &&
        text.charCodeAt(pos + 1) === 0x2e
      ) {
        const last = normalized.length - 1
        if (last >= 0 && normalized[last] !== "..") {
          normalized.pop()
        } else if (isRelative) {
          normalized.push("..")
        }
      } else {
        normalized.push(text.slice(pos, segEnd))
      }
    }
    if (slash < 0) break
    pos = slash + 1
  }

  if (normalized.length === 0) {
    if (isRelative) return CURRENT_PATH
    if (bodyStart === 1) return POSIX_ROOT_PATH
    return pathValue(copyPathPart(text, 0, bodyStart))
  }
  const prefix = isRelative
    ? relativePrefix(normalized[0] ?? "")
    : copyPathPart(text, 0, bodyStart)
  // A single-element join may return the original slice.
  const only = normalized.length === 1 ? normalized[0] : undefined
  const body =
    only !== undefined
      ? copyPathPart(only, 0, only.length)
      : normalized.join("/")
  return pathValue(`${prefix}${body}`)
}

export function join(childPath: Path, base: Path): Either<PathError, Path> {
  const childText = PathBox.text(childPath)
  const childLen = childText.length
  if (childLen > 0) {
    const c0 = childText.charCodeAt(0)
    if (
      c0 === 0x2f ||
      (childLen >= 3 &&
        isAsciiLetter(c0) &&
        childText.charCodeAt(1) === 0x3a &&
        childText.charCodeAt(2) === 0x2f)
    ) {
      return Left(AbsoluteChildPath)
    }
  }
  if (childText === ".") return Right(base)
  const baseText = PathBox.text(base)
  if (baseText === ".") return Right(childPath)
  return Right(pathValue(appendPath(baseText, childText)))
}

export function child(name: string, base: Path): Either<PathError, Path> {
  const len = name.length
  if (
    len === 0 ||
    (len === 1 && name.charCodeAt(0) === 0x2e) ||
    (len === 2 && name.charCodeAt(0) === 0x2e && name.charCodeAt(1) === 0x2e) ||
    name.indexOf("/") >= 0 ||
    name.indexOf("\\") >= 0 ||
    name.indexOf("\0") >= 0
  ) {
    return Left(InvalidPathSegment(name))
  }
  return Right(pathValue(appendPath(PathBox.text(base), name)))
}

export function parent(value: Path): Maybe<Path> {
  const text = PathBox.text(value)
  const bodyStart = rootBodyStart(text)
  if (bodyStart === 0 && text === ".") return Nothing
  let end = text.length
  while (end > bodyStart && text.charCodeAt(end - 1) === 0x2f) end -= 1
  if (end <= bodyStart) return Nothing
  const lastSlash = text.lastIndexOf("/", end - 1)
  if (lastSlash < bodyStart) {
    if (bodyStart === 0) return Just(CURRENT_PATH)
    if (bodyStart === 1) return Just(POSIX_ROOT_PATH)
    return Just(pathValue(copyPathPart(text, 0, bodyStart)))
  }
  return Just(pathValue(copyPathPart(text, 0, lastSlash)))
}

export function fileName(value: Path): Maybe<string> {
  const text = PathBox.text(value)
  const bodyStart = rootBodyStart(text)
  let end = text.length
  while (end > bodyStart && text.charCodeAt(end - 1) === 0x2f) end -= 1
  if (end <= bodyStart) return Nothing
  const lastSlash = text.lastIndexOf("/", end - 1)
  const nameStart = lastSlash < bodyStart ? bodyStart : lastSlash + 1
  if (nameStart >= end) return Nothing
  return Just(
    nameStart === 0 && end === text.length
      ? text
      : copyPathPart(text, nameStart, end)
  )
}

export function extension(value: Path): Maybe<string> {
  const text = PathBox.text(value)
  const bodyStart = rootBodyStart(text)
  let end = text.length
  while (end > bodyStart && text.charCodeAt(end - 1) === 0x2f) end -= 1
  if (end <= bodyStart) return Nothing
  const lastSlash = text.lastIndexOf("/", end - 1)
  const nameStart = lastSlash < bodyStart ? bodyStart : lastSlash + 1
  const dot = text.lastIndexOf(".", end - 1)
  return dot <= nameStart || dot === end - 1
    ? Nothing
    : Just(copyPathPart(text, dot + 1, end))
}

function validate(text: string): PathError | undefined {
  const len = text.length
  if (len === 0) return EmptyPath
  const nul = text.indexOf("\0")
  if (nul >= 0) return PathContainsNul({ offset: nul })
  const backslash = text.indexOf("\\")
  if (backslash >= 0) return PathContainsBackslash({ offset: backslash })
  const c0 = text.charCodeAt(0)
  if (
    len >= 2 &&
    isAsciiLetter(c0) &&
    text.charCodeAt(1) === 0x3a &&
    (len < 3 || text.charCodeAt(2) !== 0x2f)
  ) {
    return InvalidDriveRoot
  }
  if (c0 === 0x2f && len >= 2 && text.charCodeAt(1) === 0x2f) {
    const s1 = text.indexOf("/", 2)
    if (s1 < 0) return InvalidUncRoot
    const serverLen = s1 - 2
    if (
      serverLen === 0 ||
      (serverLen === 1 && text.charCodeAt(2) === 0x2e) ||
      (serverLen === 2 &&
        text.charCodeAt(2) === 0x2e &&
        text.charCodeAt(3) === 0x2e)
    ) {
      return InvalidUncRoot
    }
    const shareStart = s1 + 1
    const s2 = text.indexOf("/", shareStart)
    const shareEnd = s2 < 0 ? len : s2
    const shareLen = shareEnd - shareStart
    if (
      shareLen === 0 ||
      (shareLen === 1 && text.charCodeAt(shareStart) === 0x2e) ||
      (shareLen === 2 &&
        text.charCodeAt(shareStart) === 0x2e &&
        text.charCodeAt(shareStart + 1) === 0x2e)
    ) {
      return InvalidUncRoot
    }
  }
  return undefined
}

function appendPath(base: string, suffix: string): string {
  let end = base.length
  while (end > 0 && base.charCodeAt(end - 1) === 0x2f) end -= 1
  return end === base.length
    ? `${base}/${suffix}`
    : `${copyPathPart(base, 0, end)}/${suffix}`
}
