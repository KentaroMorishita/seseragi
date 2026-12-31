import type { Effect, EffectContext, Unit } from "./effect"
import type { WebUrl } from "./html"
import { parseWebUrl } from "./html"
import { hasUserInfo } from "./http-client"
import type { ServiceResult } from "./service"
import { serviceEffect, serviceFailure, serviceSuccess } from "./service"
import { type MutableSignal, make, type Signal, set } from "./signal"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"
import { copyString } from "./text-core"

const urlBrand = Symbol("seseragi.navigation.url")
const queryBrand = Symbol("seseragi.navigation.query")
const locationBrand = Symbol("seseragi.navigation.location")

export type Url = Readonly<{
  readonly [urlBrand]: true
  readonly href: string
}>

export type Query = Readonly<{
  readonly [queryBrand]: true
  readonly entries: ReadonlyArray<Readonly<{ name: string; value: string }>>
}>

export type Location = Readonly<{
  readonly [locationBrand]: true
  readonly url: Url
}>

export type UrlBuildError =
  | Readonly<{ readonly tag: "InvalidUrl"; readonly value: { offset: number } }>
  | Readonly<{ readonly tag: "UnsupportedUrlScheme"; readonly value: string }>
  | Readonly<{ readonly tag: "UrlContainsUserInfo" }>
  | Readonly<{
      readonly tag: "InvalidPercentEncoding"
      readonly value: { offset: number }
    }>

export type NavigationError =
  | Readonly<{
      readonly tag: "CrossOriginNavigation"
      readonly value: { expected: string; actual: string }
    }>
  | Readonly<{ readonly tag: "NavigationUnavailable"; readonly value: string }>
  | Readonly<{
      readonly tag: "NavigationSecurityFailure"
      readonly value: string
    }>

export const InvalidUrl = (value: { offset: number }): UrlBuildError =>
  Object.freeze({ tag: "InvalidUrl", value: Object.freeze({ ...value }) })

export const UnsupportedUrlScheme = (value: string): UrlBuildError =>
  Object.freeze({ tag: "UnsupportedUrlScheme", value })

export const UrlContainsUserInfo: UrlBuildError = /* @__PURE__ */ Object.freeze(
  {
    tag: "UrlContainsUserInfo",
  }
)

export const InvalidPercentEncoding = (value: {
  offset: number
}): UrlBuildError =>
  Object.freeze({
    tag: "InvalidPercentEncoding",
    value: Object.freeze({ ...value }),
  })

export const CrossOriginNavigation = (value: {
  expected: string
  actual: string
}): NavigationError =>
  Object.freeze({
    tag: "CrossOriginNavigation",
    value: Object.freeze({ ...value }),
  })

export const NavigationUnavailable = (value: string): NavigationError =>
  Object.freeze({ tag: "NavigationUnavailable", value })

export const NavigationSecurityFailure = (value: string): NavigationError =>
  Object.freeze({ tag: "NavigationSecurityFailure", value })

export type Navigation = Readonly<{
  current: (
    context: EffectContext
  ) => Promise<ServiceResult<NavigationError, Location>>
  push: (
    url: Url,
    context: EffectContext
  ) => Promise<ServiceResult<NavigationError, Location>>
  replace: (
    url: Url,
    context: EffectContext
  ) => Promise<ServiceResult<NavigationError, Location>>
  back: (
    context: EffectContext
  ) => Promise<ServiceResult<NavigationError, Unit>>
  forward: (
    context: EffectContext
  ) => Promise<ServiceResult<NavigationError, Unit>>
  nextChange: (context: EffectContext) => Promise<Location>
}>

export type NavigationEnvironment = Readonly<{ navigation: Navigation }>

export const emptyQuery: Query = freezeQuery([])

export function parseUrl(value: string): Either<UrlBuildError, Url> {
  return parseAbsoluteOrResolved(value)
}

export function resolveUrl(
  reference: string,
  base: Url
): Either<UrlBuildError, Url> {
  return parseAbsoluteOrResolved(reference, base.href)
}

export function renderUrl(value: Url): string {
  return value.href
}

export function urlOrigin(value: Url): string {
  return copyString(new URL(value.href).origin)
}

// The part is copied, so that it does not keep the whole URL in memory.
// A browser location can contain escaped bytes that are not valid UTF-8.
function decodeUrlPart(source: string): string {
  const part = copyString(source)
  if (!part.includes("%")) return part
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true })
  return part.replace(/(?:%[0-9A-Fa-f]{2})+/g, (run) => {
    const bytes = new Uint8Array(run.length / 3)
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Number.parseInt(run.slice(i * 3 + 1, i * 3 + 3), 16)
    }
    return decoder.decode(bytes)
  })
}

export function pathSegments(value: Url): ReadonlyArray<string> {
  const pathname = new URL(value.href).pathname
  if (pathname === "/") return Object.freeze([])
  return Object.freeze(pathname.slice(1).split("/").map(decodeUrlPart))
}

export function withPathSegments(
  segments: ReadonlyArray<string>,
  value: Url
): Url {
  const parsed = new URL(value.href)
  parsed.pathname =
    segments.length === 0
      ? "/"
      : `/${segments.map((segment) => encodeURIComponent(segment)).join("/")}`
  return freezeUrl(parsed.href)
}

export function urlQuery(value: Url): Query {
  return queryFromSearchParams(new URL(value.href).searchParams)
}

export function withQuery(query: Query, value: Url): Url {
  const parsed = new URL(value.href)
  const rendered = renderQuery(query)
  parsed.search = rendered.length === 0 ? "" : `?${rendered}`
  return freezeUrl(parsed.href)
}

export function urlFragment(value: Url): Maybe<string> {
  const fragment = new URL(value.href).hash
  return fragment.length === 0
    ? Nothing
    : Just(decodeUrlPart(fragment.slice(1)))
}

export function withFragment(fragment: string, value: Url): Url {
  const parsed = new URL(value.href)
  parsed.hash = encodeURIComponent(fragment)
  return freezeUrl(parsed.href)
}

export function withoutFragment(value: Url): Url {
  const parsed = new URL(value.href)
  parsed.hash = ""
  return freezeUrl(parsed.href)
}

export function parseQuery(value: string): Either<UrlBuildError, Query> {
  const invalid = invalidPercentOffset(value)
  if (invalid !== undefined)
    return Left(InvalidPercentEncoding({ offset: invalid }))
  return Right(queryFromSearchParams(new URLSearchParams(value)))
}

export function appendQuery(name: string, value: string, query: Query): Query {
  return freezeQuery([...query.entries, Object.freeze({ name, value })])
}

export function setQuery(name: string, value: string, query: Query): Query {
  const first = query.entries.findIndex((entry) => entry.name === name)
  const filtered = query.entries.filter((entry) => entry.name !== name)
  const index = first < 0 ? filtered.length : first
  return freezeQuery([
    ...filtered.slice(0, index),
    Object.freeze({ name, value }),
    ...filtered.slice(index),
  ])
}

export function removeQuery(name: string, query: Query): Query {
  return freezeQuery(query.entries.filter((entry) => entry.name !== name))
}

export function queryValues(name: string, query: Query): ReadonlyArray<string> {
  return Object.freeze(
    query.entries
      .filter((entry) => entry.name === name)
      .map((entry) => entry.value)
  )
}

export function queryEntries(
  query: Query
): ReadonlyArray<readonly [string, string]> {
  return Object.freeze(
    query.entries.map(({ name, value }) =>
      Object.freeze([name, value] as const)
    )
  )
}

export function renderQuery(query: Query): string {
  const params = new URLSearchParams()
  for (const { name, value } of query.entries) params.append(name, value)
  return params.toString()
}

export function toWebUrl(value: Url): WebUrl {
  const parsed = parseWebUrl(value.href)
  if (parsed.tag === "Left") {
    throw new TypeError("normalized navigation URL must be a valid WebUrl")
  }
  return parsed.value
}

export function locationUrl(value: Location): Url {
  return value.url
}

export function current(
  _unit?: Unit
): Effect<NavigationEnvironment, NavigationError, Location> {
  return serviceEffect((environment, context) =>
    environment.navigation.current(context)
  )
}

export function push(
  value: Url
): Effect<NavigationEnvironment, NavigationError, Location> {
  return serviceEffect((environment, context) =>
    environment.navigation.push(value, context)
  )
}

export function replace(
  value: Url
): Effect<NavigationEnvironment, NavigationError, Location> {
  return serviceEffect((environment, context) =>
    environment.navigation.replace(value, context)
  )
}

export function back(
  _unit?: Unit
): Effect<NavigationEnvironment, NavigationError, Unit> {
  return serviceEffect((environment, context) =>
    environment.navigation.back(context)
  )
}

export function forward(
  _unit?: Unit
): Effect<NavigationEnvironment, NavigationError, Unit> {
  return serviceEffect((environment, context) =>
    environment.navigation.forward(context)
  )
}

export function locationSignal(
  _unit?: Unit
): Effect<NavigationEnvironment, NavigationError, Signal<Location>> {
  return serviceEffect(async (environment, context) => {
    const initial = await environment.navigation.current(context)
    if (initial.kind === "failure") return initial
    const source = await make(initial.value)(environment, context)
    void pumpLocationChanges(environment, context, source, initial.value)
    return serviceSuccess(source)
  })
}

export function errorMessage(error: NavigationError): string {
  if (error.tag === "CrossOriginNavigation") {
    return `${error.tag}: expected ${error.value.expected}, actual ${error.value.actual}`
  }
  return `${error.tag}: ${error.value}`
}

export function navigationSuccess<Success>(
  value: Success
): ServiceResult<never, Success> {
  return serviceSuccess(value)
}

export function navigationFailure(
  error: NavigationError
): ServiceResult<NavigationError, never> {
  return serviceFailure(error)
}

// The browser supplies the location, including any literal percent signs.
export function locationFromHref(href: string): Location {
  const parsed = normalizeHttpUrl(href)
  if (parsed.tag === "Left") {
    throw new TypeError("navigation provider returned an invalid location URL")
  }
  return Object.freeze({
    [locationBrand]: true as const,
    url: parsed.value,
  })
}

// `set` waits for the observers, and the browser can move on meanwhile. Reading
// the location after the wait for the next change starts leaves no gap: the
// Signal can skip a location, but it always reaches the last one.
async function pumpLocationChanges(
  environment: NavigationEnvironment,
  context: EffectContext,
  source: MutableSignal<Location>,
  initial: Location
): Promise<void> {
  try {
    let published = initial.url.href
    let changed = false
    while (!context.cancelled) {
      const change = environment.navigation.nextChange(context)
      // The loop can end before it waits for this change.
      change.catch(() => undefined)
      const now = await environment.navigation.current(context)
      if (
        now.kind === "success" &&
        (changed || now.value.url.href !== published)
      ) {
        published = now.value.url.href
        await set(now.value, source)(environment, context)
      }
      await change
      changed = true
    }
  } catch {
    // A Signal cannot acquire a new typed failure after construction. Provider
    // shutdown and caller cancellation therefore terminate this detached pump;
    // bridge defects remain observable at the operation boundary that created
    // the Signal.
  }
}

function parseAbsoluteOrResolved(
  value: string,
  base?: string
): Either<UrlBuildError, Url> {
  const invalid = invalidPercentOffset(value)
  if (invalid !== undefined)
    return Left(InvalidPercentEncoding({ offset: invalid }))
  return normalizeHttpUrl(value, base)
}

function normalizeHttpUrl(
  value: string,
  base?: string
): Either<UrlBuildError, Url> {
  let parsed: URL
  try {
    parsed = base === undefined ? new URL(value) : new URL(value, base)
  } catch {
    return Left(InvalidUrl({ offset: 0 }))
  }
  const scheme = parsed.protocol.slice(0, -1).toLowerCase()
  if (scheme !== "http" && scheme !== "https") {
    return Left(UnsupportedUrlScheme(scheme))
  }
  if (
    parsed.username.length > 0 ||
    parsed.password.length > 0 ||
    hasUserInfo(
      value,
      base === undefined ? undefined : base.slice(0, base.indexOf(":"))
    )
  ) {
    return Left(UrlContainsUserInfo)
  }
  return Right(freezeUrl(parsed.href))
}

function invalidPercentOffset(value: string): number | undefined {
  let index = 0
  while (index < value.length) {
    if (value[index] !== "%") {
      index += 1
      continue
    }
    const bytes: number[] = []
    const offsets: number[] = []
    while (index < value.length && value[index] === "%") {
      const hex = value.slice(index + 1, index + 3)
      if (!/^[0-9a-fA-F]{2}$/.test(hex)) {
        return index
      }
      bytes.push(Number.parseInt(hex, 16))
      offsets.push(index)
      index += 3
    }
    const invalidUtf8 = invalidUtf8RunOffset(bytes, offsets)
    if (invalidUtf8 !== undefined) return invalidUtf8
  }
  return undefined
}

function invalidUtf8RunOffset(
  bytes: ReadonlyArray<number>,
  offsets: ReadonlyArray<number>
): number | undefined {
  let i = 0
  while (i < bytes.length) {
    const b0 = bytes[i]!
    const start = offsets[i]!
    if (b0 < 0x80) {
      i += 1
      continue
    }
    if (b0 >= 0xc2 && b0 <= 0xdf) {
      if (i + 1 >= bytes.length || !isContinuationByte(bytes[i + 1]!)) {
        return start
      }
      i += 2
      continue
    }
    if (b0 >= 0xe0 && b0 <= 0xef) {
      if (i + 2 >= bytes.length) return start
      const b1 = bytes[i + 1]!
      const b2 = bytes[i + 2]!
      const validB1 =
        b0 === 0xe0
          ? b1 >= 0xa0 && b1 <= 0xbf
          : b0 === 0xed
            ? b1 >= 0x80 && b1 <= 0x9f
            : isContinuationByte(b1)
      if (!validB1 || !isContinuationByte(b2)) return start
      i += 3
      continue
    }
    if (b0 >= 0xf0 && b0 <= 0xf4) {
      if (i + 3 >= bytes.length) return start
      const b1 = bytes[i + 1]!
      const b2 = bytes[i + 2]!
      const b3 = bytes[i + 3]!
      const validB1 =
        b0 === 0xf0
          ? b1 >= 0x90 && b1 <= 0xbf
          : b0 === 0xf4
            ? b1 >= 0x80 && b1 <= 0x8f
            : isContinuationByte(b1)
      if (!validB1 || !isContinuationByte(b2) || !isContinuationByte(b3)) {
        return start
      }
      i += 4
      continue
    }
    return start
  }
  return undefined
}

function isContinuationByte(byte: number): boolean {
  return byte >= 0x80 && byte <= 0xbf
}

function freezeUrl(href: string): Url {
  return Object.freeze({ [urlBrand]: true as const, href })
}

function freezeQuery(
  entries: ReadonlyArray<Readonly<{ name: string; value: string }>>
): Query {
  return Object.freeze({
    [queryBrand]: true as const,
    entries: Object.freeze(
      entries.map(({ name, value }) => Object.freeze({ name, value }))
    ),
  })
}

function queryFromSearchParams(params: URLSearchParams): Query {
  return freezeQuery(
    [...params].map(([name, value]) => ({
      name: copyString(name),
      value: copyString(value),
    }))
  )
}
