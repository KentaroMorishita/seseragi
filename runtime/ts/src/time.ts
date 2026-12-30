import { createInstant, type Instant, instantNanoseconds } from "./clock-value"
import type { Effect, EffectContext, Unit } from "./effect"
import type { Eq } from "./equality"
import { serviceEffect, type serviceFailure, serviceSuccess } from "./service"
import {
  constructorDocument,
  defineShow,
  recordConstructorDocument,
  text,
} from "./show"
import { type Either, Left, Right } from "./sum"
import {
  type RuleLocalResolution,
  resolveTimeZoneLocal,
  timeZoneOffsetAtEpochSecond,
} from "./timezone-rules.js"

const NANOS_PER_SECOND = 1_000_000_000n
const SECONDS_PER_DAY = 86_400n
const NANOS_PER_DAY = SECONDS_PER_DAY * NANOS_PER_SECOND
const LAST_BUNDLED_YEAR = 2499
const FIRST_BUNDLED_YEAR = 1800
const FIRST_BUNDLED_EPOCH_SECOND = -5_364_662_400n
const LAST_BUNDLED_EPOCH_SECOND = 16_725_225_599n
const DAYS_IN_MONTH = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] as const
const POW10_NANO = [
  1, 10, 100, 1_000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000,
] as const
const TWO_DIGITS: readonly string[] = (() => {
  const table: string[] = []
  for (let i = 0; i < 100; i += 1) table.push(i < 10 ? `0${i}` : String(i))
  return table
})()

export type DateTimeError =
  | Readonly<{
      tag: "InvalidDate"
      value: Readonly<{ year: number; month: number; day: number }>
    }>
  | Readonly<{
      tag: "InvalidTime"
      value: Readonly<{
        hour: number
        minute: number
        second: number
        nanosecond: number
      }>
    }>
  | Readonly<{ tag: "InvalidUtcOffsetSeconds"; value: number }>
  | Readonly<{
      tag: "InvalidDateTimeText"
      value: Readonly<{ offset: number }>
    }>

export type TimeZoneError =
  | Readonly<{ tag: "UnknownTimeZone"; value: string }>
  | Readonly<{ tag: "TimeZoneDatabaseUnavailable"; value: string }>
  | Readonly<{
      tag: "TimeZoneDatabaseVersionMismatch"
      value: Readonly<{ required: string; actual: string }>
    }>

type DateFields = Readonly<{ year: number; month: number; day: number }>
type TimeFields = Readonly<{
  hour: number
  minute: number
  second: number
  nanosecond: number
}>

declare const localDateBrand: unique symbol
declare const localTimeBrand: unique symbol
declare const localDateTimeBrand: unique symbol
declare const utcOffsetBrand: unique symbol
declare const offsetDateTimeBrand: unique symbol
declare const timeZoneBrand: unique symbol
declare const zonedDateTimeBrand: unique symbol

export type LocalDate = Readonly<{ readonly [localDateBrand]: true }>
export type LocalTime = Readonly<{ readonly [localTimeBrand]: true }>
export type LocalDateTime = Readonly<{ readonly [localDateTimeBrand]: true }>
export type UtcOffset = Readonly<{ readonly [utcOffsetBrand]: true }>
export type OffsetDateTime = Readonly<{
  readonly [offsetDateTimeBrand]: true
}>
export type TimeZone = Readonly<{ readonly [timeZoneBrand]: true }>
export type ZonedDateTime = Readonly<{
  readonly [zonedDateTimeBrand]: true
}>

export type LocalResolution =
  | Readonly<{ tag: "Unique"; value: ZonedDateTime }>
  | Readonly<{
      tag: "Ambiguous"
      value: Readonly<{ earlier: ZonedDateTime; later: ZonedDateTime }>
    }>
  | Readonly<{
      tag: "Gap"
      value: Readonly<{
        transition: Instant
        offsetBefore: UtcOffset
        offsetAfter: UtcOffset
      }>
    }>

type OffsetDateTimeFields = Readonly<{ instant: Instant; offset: UtcOffset }>
type TimeZoneFields = Readonly<{ id: string; version: string }>
type ZonedDateTimeFields = Readonly<{
  instant: Instant
  local: LocalDateTime
  offset: UtcOffset
  zone: TimeZone
}>

const dates = new WeakMap<object, DateFields>()
const times = new WeakMap<object, TimeFields>()
const localDateTimes = new WeakMap<
  object,
  Readonly<{ date: LocalDate; time: LocalTime }>
>()
const offsets = new WeakMap<object, number>()
const offsetDateTimes = new WeakMap<object, OffsetDateTimeFields>()
const timeZones = new WeakMap<object, TimeZoneFields>()
const zonedDateTimes = new WeakMap<object, ZonedDateTimeFields>()

export const InvalidDate = (value: DateFields): DateTimeError => ({
  tag: "InvalidDate",
  value,
})

export const InvalidTime = (value: TimeFields): DateTimeError => ({
  tag: "InvalidTime",
  value,
})

export const InvalidUtcOffsetSeconds = (value: number): DateTimeError => ({
  tag: "InvalidUtcOffsetSeconds",
  value,
})

export const InvalidDateTimeText = (value: {
  readonly offset: number
}): DateTimeError => ({ tag: "InvalidDateTimeText", value })

export const UnknownTimeZone = (value: string): TimeZoneError => ({
  tag: "UnknownTimeZone",
  value,
})

export const TimeZoneDatabaseUnavailable = (value: string): TimeZoneError => ({
  tag: "TimeZoneDatabaseUnavailable",
  value,
})

export const TimeZoneDatabaseVersionMismatch = (value: {
  readonly required: string
  readonly actual: string
}): TimeZoneError => ({ tag: "TimeZoneDatabaseVersionMismatch", value })

export const Unique = (value: ZonedDateTime): LocalResolution => ({
  tag: "Unique",
  value,
})

export const Ambiguous = (value: {
  readonly earlier: ZonedDateTime
  readonly later: ZonedDateTime
}): LocalResolution => ({ tag: "Ambiguous", value })

export const Gap = (value: {
  readonly transition: Instant
  readonly offsetBefore: UtcOffset
  readonly offsetAfter: UtcOffset
}): LocalResolution => ({ tag: "Gap", value })

export function localDate(
  year: number,
  month: number,
  day: number
): Either<DateTimeError, LocalDate> {
  if (!validDate(year, month, day)) {
    return Left(InvalidDate({ year, month, day }))
  }
  return Right(makeDate({ year, month, day }))
}

export function localTime(
  hour: number,
  minute: number,
  second: number,
  nanosecond: number
): Either<DateTimeError, LocalTime> {
  if (
    !Number.isSafeInteger(hour) ||
    !Number.isSafeInteger(minute) ||
    !Number.isSafeInteger(second) ||
    !Number.isSafeInteger(nanosecond) ||
    hour < 0 ||
    hour > 23 ||
    minute < 0 ||
    minute > 59 ||
    second < 0 ||
    second > 59 ||
    nanosecond < 0 ||
    nanosecond > 999_999_999
  ) {
    return Left(InvalidTime({ hour, minute, second, nanosecond }))
  }
  return Right(makeTime({ hour, minute, second, nanosecond }))
}

export function localDateTime(date: LocalDate, time: LocalTime): LocalDateTime {
  dateFields(date)
  timeFields(time)
  const value = Object.freeze({}) as LocalDateTime
  localDateTimes.set(value, Object.freeze({ date, time }))
  return value
}

export function utcOffset(seconds: number): Either<DateTimeError, UtcOffset> {
  if (!Number.isSafeInteger(seconds) || Math.abs(seconds) > 18 * 60 * 60) {
    return Left(InvalidUtcOffsetSeconds(seconds))
  }
  return Right(makeOffset(seconds))
}

function parseTwoDigits(text: string, offset: number): number {
  const a = text.charCodeAt(offset) - 48
  const b = text.charCodeAt(offset + 1) - 48
  if (a < 0 || a > 9 || b < 0 || b > 9) return -1
  return a * 10 + b
}

function parseLocalDateFields(
  text: string,
  start: number,
  end: number
): DateFields | null {
  const len = end - start
  if (len === 10) {
    if (
      text.charCodeAt(start + 4) !== 45 ||
      text.charCodeAt(start + 7) !== 45
    ) {
      return null
    }
    const yHi = parseTwoDigits(text, start)
    const yLo = parseTwoDigits(text, start + 2)
    const month = parseTwoDigits(text, start + 5)
    const day = parseTwoDigits(text, start + 8)
    if (yHi < 0 || yLo < 0 || month < 0 || day < 0) return null
    return { year: yHi * 100 + yLo, month, day }
  }
  if (len >= 13) {
    const sign = text.charCodeAt(start)
    if (sign !== 43 && sign !== 45) return null
    if (text.charCodeAt(end - 6) !== 45 || text.charCodeAt(end - 3) !== 45) {
      return null
    }
    const month = parseTwoDigits(text, end - 5)
    const day = parseTwoDigits(text, end - 2)
    if (month < 0 || day < 0) return null
    const yearEnd = end - 6
    for (let i = start + 1; i < yearEnd; i += 1) {
      const code = text.charCodeAt(i)
      if (code < 48 || code > 57) return null
    }
    const year = Number(text.slice(start, yearEnd))
    // A year from 0 to 9999 is written with four digits and no sign. Like a
    // year outside the range of Int, it fails at offset 0, the sign.
    if (year >= 0 && year <= 9999) return { year: Number.NaN, month, day }
    return { year, month, day }
  }
  return null
}

function parseLocalTimeFields(
  text: string,
  start: number,
  end: number
): TimeFields | null {
  const len = end - start
  if (
    len < 8 ||
    text.charCodeAt(start + 2) !== 58 ||
    text.charCodeAt(start + 5) !== 58
  ) {
    return null
  }
  const hour = parseTwoDigits(text, start)
  const minute = parseTwoDigits(text, start + 3)
  const second = parseTwoDigits(text, start + 6)
  if (hour < 0 || minute < 0 || second < 0) return null
  if (len === 8) return { hour, minute, second, nanosecond: 0 }
  if (text.charCodeAt(start + 8) !== 46) return null
  const fracLen = len - 9
  if (fracLen < 1 || fracLen > 9) return null
  let nanosecond = 0
  for (let i = start + 9; i < end; i += 1) {
    const digit = text.charCodeAt(i) - 48
    if (digit < 0 || digit > 9) return null
    nanosecond = nanosecond * 10 + digit
  }
  nanosecond *= POW10_NANO[9 - fracLen]!
  return { hour, minute, second, nanosecond }
}

export function parseLocalDate(text: string): Either<DateTimeError, LocalDate> {
  const fields = parseLocalDateFields(text, 0, text.length)
  if (fields === null) return textFailure(text, "date")
  if (!Number.isSafeInteger(fields.year)) return textFailureAt(0)
  return localDate(fields.year, fields.month, fields.day)
}

export function parseLocalTime(text: string): Either<DateTimeError, LocalTime> {
  const fields = parseLocalTimeFields(text, 0, text.length)
  if (fields === null) return textFailure(text, "time")
  return localTime(fields.hour, fields.minute, fields.second, fields.nanosecond)
}

export function parseLocalDateTime(
  text: string
): Either<DateTimeError, LocalDateTime> {
  const separator = text.indexOf("T")
  if (separator <= 0 || separator !== text.lastIndexOf("T")) {
    return textFailure(text, "dateTime")
  }
  const dFields = parseLocalDateFields(text, 0, separator)
  if (dFields === null) return textFailure(text, "dateTime")
  if (!Number.isSafeInteger(dFields.year)) return textFailureAt(0)
  if (!validDate(dFields.year, dFields.month, dFields.day)) {
    return Left(InvalidDate(dFields))
  }
  const tFields = parseLocalTimeFields(text, separator + 1, text.length)
  if (tFields === null) return textFailure(text, "dateTime")
  if (
    tFields.hour > 23 ||
    tFields.minute > 59 ||
    tFields.second > 59 ||
    tFields.nanosecond > 999_999_999
  ) {
    return Left(InvalidTime(tFields))
  }
  return Right(localDateTime(makeDate(dFields), makeTime(tFields)))
}

export function parseOffsetDateTime(
  text: string
): Either<DateTimeError, OffsetDateTime> {
  const len = text.length
  let localEnd = -1
  let offsetSecs = 0
  if (len >= 1 && text.charCodeAt(len - 1) === 90) {
    localEnd = len - 1
  } else {
    // `+HH:mm`, or `+HH:mm:ss` for an offset with seconds.
    const size = isOffsetSign(text, len - 6) ? 6 : 9
    const signPos = len - size
    if (
      isOffsetSign(text, signPos) &&
      text.charCodeAt(signPos + 3) === 58 &&
      (size === 6 || text.charCodeAt(signPos + 6) === 58)
    ) {
      const hour = parseTwoDigits(text, signPos + 1)
      const minute = parseTwoDigits(text, signPos + 4)
      const second = size === 6 ? 0 : parseTwoDigits(text, signPos + 7)
      if (hour >= 0 && minute >= 0 && second >= 0) {
        localEnd = signPos
        offsetSecs =
          (text.charCodeAt(signPos) === 45 ? -1 : 1) *
          (hour * 3600 + minute * 60 + second)
      }
    }
  }
  if (localEnd < 0) return textFailure(text, "offsetDateTime")

  const separator = text.indexOf("T")
  if (
    separator <= 0 ||
    separator >= localEnd ||
    text.indexOf("T", separator + 1) !== -1
  ) {
    return textFailure(text, "offsetDateTime")
  }
  const dFields = parseLocalDateFields(text, 0, separator)
  if (dFields === null) return textFailure(text, "offsetDateTime")
  if (!Number.isSafeInteger(dFields.year)) return textFailureAt(0)
  if (!validDate(dFields.year, dFields.month, dFields.day)) {
    return Left(InvalidDate(dFields))
  }
  const tFields = parseLocalTimeFields(text, separator + 1, localEnd)
  if (tFields === null) return textFailure(text, "offsetDateTime")
  if (
    tFields.hour > 23 ||
    tFields.minute > 59 ||
    tFields.second > 59 ||
    tFields.nanosecond > 999_999_999
  ) {
    return Left(InvalidTime(tFields))
  }
  if (localEnd < len - 1) {
    const minute = parseTwoDigits(text, localEnd + 4)
    if (minute > 59) return textFailureAt(localEnd + 4)
    if (localEnd < len - 6 && parseTwoDigits(text, localEnd + 7) > 59) {
      return textFailureAt(localEnd + 7)
    }
  }
  if (Math.abs(offsetSecs) > 18 * 60 * 60) {
    return Left(InvalidUtcOffsetSeconds(offsetSecs))
  }
  const day = daysFromCivil(dFields.year, dFields.month, dFields.day)
  const localSecs = BigInt(
    tFields.hour * 3600 + tFields.minute * 60 + tFields.second
  )
  const instant = createInstant(
    day * NANOS_PER_DAY +
      (localSecs - BigInt(offsetSecs)) * NANOS_PER_SECOND +
      BigInt(tFields.nanosecond)
  )
  return Right(makeOffsetDateTime(instant, makeOffset(offsetSecs)))
}

export function formatLocalDate(value: LocalDate): string {
  const { year, month, day } = dateFields(value)
  return `${formatYear(year)}-${two(month)}-${two(day)}`
}

function formatNanoseconds(nanosecond: number): string {
  if (nanosecond === 0) return ""
  let digits = 9
  let value = nanosecond
  while (value % 1000 === 0) {
    value /= 1000
    digits -= 3
  }
  while (value % 10 === 0) {
    value /= 10
    digits -= 1
  }
  const raw = String(value)
  return raw.length === digits ? `.${raw}` : `.${raw.padStart(digits, "0")}`
}

export function formatLocalTime(value: LocalTime): string {
  const { hour, minute, second, nanosecond } = timeFields(value)
  return `${two(hour)}:${two(minute)}:${two(second)}${formatNanoseconds(nanosecond)}`
}

export function formatLocalDateTime(value: LocalDateTime): string {
  const fields = localFields(value)
  return `${formatLocalDate(fields.date)}T${formatLocalTime(fields.time)}`
}

export function formatOffsetDateTime(value: OffsetDateTime): string {
  const fields = offsetDateTimeFields(value)
  const secs = offsetSeconds(fields.offset)
  const localNanos =
    instantNanoseconds(fields.instant) + BigInt(secs) * NANOS_PER_SECOND
  const day = floorDiv(localNanos, NANOS_PER_DAY)
  const withinDay = localNanos - day * NANOS_PER_DAY
  const civil = civilFromDays(day)
  const secondOfDay = Number(withinDay / NANOS_PER_SECOND)
  const nanosecond = Number(withinDay % NANOS_PER_SECOND)
  const hour = (secondOfDay / 3600) | 0
  const rem = secondOfDay - hour * 3600
  const minute = (rem / 60) | 0
  const second = rem - minute * 60
  return `${formatYear(civil.year)}-${two(civil.month)}-${two(civil.day)}T${two(hour)}:${two(minute)}:${two(second)}${formatNanoseconds(nanosecond)}${formatOffset(secs)}`
}

export function atOffset(offset: UtcOffset, instant: Instant): OffsetDateTime {
  offsetSeconds(offset)
  instantNanoseconds(instant)
  return makeOffsetDateTime(instant, offset)
}

export function offsetInstant(value: OffsetDateTime): Instant {
  return offsetDateTimeFields(value).instant
}

export function offsetLocalDateTime(value: OffsetDateTime): LocalDateTime {
  const fields = offsetDateTimeFields(value)
  return localFromEpochNanoseconds(
    instantNanoseconds(fields.instant) +
      BigInt(offsetSeconds(fields.offset)) * NANOS_PER_SECOND
  )
}

export type TimeZones = Readonly<{
  databaseVersion: (context: EffectContext) => Promise<string>
  loadTimeZone: (
    id: string,
    context: EffectContext
  ) => Promise<
    | ReturnType<typeof serviceSuccess<TimeZone>>
    | ReturnType<typeof serviceFailure<TimeZoneError>>
  >
}>

export type TimeZonesEnvironment = Readonly<{ timeZones: TimeZones }>

export function databaseVersion(
  _unit?: Unit
): Effect<TimeZonesEnvironment, never, string> {
  return serviceEffect(async (environment, context) =>
    serviceSuccess(await environment.timeZones.databaseVersion(context))
  )
}

export function loadTimeZone(
  id: string
): Effect<TimeZonesEnvironment, TimeZoneError, TimeZone> {
  return serviceEffect((environment, context) =>
    environment.timeZones.loadTimeZone(id, context)
  )
}

export function createTimeZone(id: string, version: string): TimeZone {
  if (id.length === 0 || version.length === 0) {
    throw new TypeError("TimeZone snapshot requires an ID and tzdb version")
  }
  const value = Object.freeze({}) as TimeZone
  timeZones.set(value, Object.freeze({ id, version }))
  return value
}

export function timeZoneProviderValue(value: TimeZone): Readonly<{
  id: string
  version: string
}> {
  return timeZoneFields(value)
}

export function timeZoneId(zone: TimeZone): string {
  return timeZoneFields(zone).id
}

export function timeZoneVersion(zone: TimeZone): string {
  return timeZoneFields(zone).version
}

export function atTimeZone(instant: Instant, zone: TimeZone): ZonedDateTime {
  const nanoseconds = instantNanoseconds(instant)
  const offsetSecs = zoneOffsetAtInstant(zone, nanoseconds)
  const offset = makeOffset(offsetSecs)
  const local = localFromEpochNanoseconds(
    nanoseconds + BigInt(offsetSecs) * NANOS_PER_SECOND
  )
  return makeZonedDateTime(instant, local, offset, zone)
}

export function resolveLocal(
  local: LocalDateTime,
  zone: TimeZone
): LocalResolution {
  const localValue = localValueFields(local)
  const mappedYear = mappedRuleYear(localValue.year)
  if (localValue.year < FIRST_BUNDLED_YEAR) {
    const offset = makeOffset(initialZoneOffset(zone))
    return Unique(zonedFromLocal(local, zone, offset))
  }
  const resolution = resolveTimeZoneLocal(timeZoneId(zone), {
    ...localValue,
    year: mappedYear,
  })
  if (resolution.kind === "unique") {
    return Unique(
      zonedFromLocal(local, zone, makeOffset(resolution.offsets[0]))
    )
  }
  if (resolution.kind === "ambiguous") {
    const values = resolution.offsets
      .map((entry) => zonedFromLocal(local, zone, makeOffset(entry)))
      .sort((left, right) =>
        instantNanoseconds(zonedInstant(left)) <
        instantNanoseconds(zonedInstant(right))
          ? -1
          : 1
      )
    return Ambiguous({
      earlier: values[0] as ZonedDateTime,
      later: values[1] as ZonedDateTime,
    })
  }
  return gapResolution(localValue.year, resolution)
}

export const utcOffsetEq: Eq<UtcOffset> = /* @__PURE__ */ Object.freeze({
  eq: (a: UtcOffset) => (b: UtcOffset) => offsetSeconds(a) === offsetSeconds(b),
})

function sameZonedDateTime(left: ZonedDateTime, right: ZonedDateTime): boolean {
  const a = zonedFields(left)
  const b = zonedFields(right)
  return (
    instantNanoseconds(a.instant) === instantNanoseconds(b.instant) &&
    offsetSeconds(a.offset) === offsetSeconds(b.offset) &&
    timeZoneId(a.zone) === timeZoneId(b.zone) &&
    timeZoneVersion(a.zone) === timeZoneVersion(b.zone)
  )
}

export const zonedDateTimeEq: Eq<ZonedDateTime> = /* @__PURE__ */ Object.freeze(
  {
    eq: (a: ZonedDateTime) => (b: ZonedDateTime) => sameZonedDateTime(a, b),
  }
)

export const localResolutionEq: Eq<LocalResolution> =
  /* @__PURE__ */ Object.freeze({
    eq: (a: LocalResolution) => (b: LocalResolution) => {
      switch (a.tag) {
        case "Unique":
          return b.tag === a.tag && sameZonedDateTime(a.value, b.value)
        case "Ambiguous":
          return (
            b.tag === a.tag &&
            sameZonedDateTime(a.value.earlier, b.value.earlier) &&
            sameZonedDateTime(a.value.later, b.value.later)
          )
        case "Gap":
          return (
            b.tag === a.tag &&
            instantNanoseconds(a.value.transition) ===
              instantNanoseconds(b.value.transition) &&
            offsetSeconds(a.value.offsetBefore) ===
              offsetSeconds(b.value.offsetBefore) &&
            offsetSeconds(a.value.offsetAfter) ===
              offsetSeconds(b.value.offsetAfter)
          )
      }
    },
  })

function offsetText(offset: UtcOffset): string {
  return formatOffset(offsetSeconds(offset))
}

function zonedText(value: ZonedDateTime): string {
  const { local, offset, zone } = zonedFields(value)
  return `${formatLocalDateTime(local)}${offsetText(offset)}[${timeZoneId(zone)}|${timeZoneVersion(zone)}]`
}

export const utcOffsetShow = /* @__PURE__ */ defineShow((value: UtcOffset) =>
  text(offsetText(value))
)
export const zonedDateTimeShow = /* @__PURE__ */ defineShow(
  (value: ZonedDateTime) => text(zonedText(value))
)
export const localResolutionShow = /* @__PURE__ */ defineShow(
  (value: LocalResolution) => {
    switch (value.tag) {
      case "Unique":
        return constructorDocument(value.tag, text(zonedText(value.value)))
      case "Ambiguous":
        return recordConstructorDocument(value.tag, [
          ["earlier", zonedText(value.value.earlier)],
          ["later", zonedText(value.value.later)],
        ])
      case "Gap":
        return recordConstructorDocument(value.tag, [
          ["transition", String(instantNanoseconds(value.value.transition))],
          ["offsetBefore", offsetText(value.value.offsetBefore)],
          ["offsetAfter", offsetText(value.value.offsetAfter)],
        ])
    }
  }
)

export function zonedInstant(value: ZonedDateTime): Instant {
  return zonedFields(value).instant
}

export function zonedLocalDateTime(value: ZonedDateTime): LocalDateTime {
  return zonedFields(value).local
}

export function zonedOffset(value: ZonedDateTime): UtcOffset {
  return zonedFields(value).offset
}

export function zonedTimeZone(value: ZonedDateTime): TimeZone {
  return zonedFields(value).zone
}

function gapResolution(
  originalYear: number,
  transition: Extract<RuleLocalResolution, { kind: "gap" }>
): LocalResolution {
  const transitionLocal = localDateTimeFromFields({
    year: originalYear,
    month: transition.transitionLocal.month,
    day: transition.transitionLocal.day,
    hour: transition.transitionLocal.hour,
    minute: transition.transitionLocal.minute,
    second: transition.transitionLocal.second,
    nanosecond: transition.transitionLocal.nanosecond,
  })
  return Gap({
    transition: createInstant(
      localEpochNanoseconds(transitionLocal) -
        BigInt(transition.offsetBefore) * NANOS_PER_SECOND
    ),
    offsetBefore: makeOffset(transition.offsetBefore),
    offsetAfter: makeOffset(transition.offsetAfter),
  })
}

function zoneOffsetAtInstant(zone: TimeZone, nanoseconds: bigint): number {
  const epochSecond = floorDiv(nanoseconds, NANOS_PER_SECOND)
  if (
    epochSecond >= FIRST_BUNDLED_EPOCH_SECOND &&
    epochSecond <= LAST_BUNDLED_EPOCH_SECOND
  ) {
    return timeZoneOffsetAtEpochSecond(timeZoneId(zone), Number(epochSecond))
  }
  if (epochSecond < FIRST_BUNDLED_EPOCH_SECOND) {
    return initialZoneOffset(zone)
  }
  const day = floorDiv(nanoseconds, NANOS_PER_DAY)
  const withinDay = nanoseconds - day * NANOS_PER_DAY
  const civil = civilFromDays(day)
  const mappedYear = mappedRuleYear(civil.year)
  const mappedDay = daysFromCivil(mappedYear, civil.month, civil.day)
  const secondOfDay = withinDay / NANOS_PER_SECOND
  const mappedSeconds = mappedDay * SECONDS_PER_DAY + secondOfDay
  return timeZoneOffsetAtEpochSecond(timeZoneId(zone), Number(mappedSeconds))
}

function initialZoneOffset(zone: TimeZone): number {
  return timeZoneOffsetAtEpochSecond(
    timeZoneId(zone),
    Number(FIRST_BUNDLED_EPOCH_SECOND)
  )
}

function mappedRuleYear(year: number): number {
  if (year <= LAST_BUNDLED_YEAR) return year
  return 2100 + modulo(year - 2100, 400)
}

function zonedFromLocal(
  local: LocalDateTime,
  zone: TimeZone,
  offset: UtcOffset
): ZonedDateTime {
  const instant = createInstant(
    localEpochNanoseconds(local) -
      BigInt(offsetSeconds(offset)) * NANOS_PER_SECOND
  )
  return makeZonedDateTime(instant, local, offset, zone)
}

function localDateTimeFromFields(
  fields: DateFields & TimeFields
): LocalDateTime {
  return localDateTime(
    makeDate({ year: fields.year, month: fields.month, day: fields.day }),
    makeTime({
      hour: fields.hour,
      minute: fields.minute,
      second: fields.second,
      nanosecond: fields.nanosecond,
    })
  )
}

function localValueFields(value: LocalDateTime): DateFields & TimeFields {
  const fields = localFields(value)
  return { ...dateFields(fields.date), ...timeFields(fields.time) }
}

function localEpochNanoseconds(value: LocalDateTime): bigint {
  const fields = localFields(value)
  const d = dateFields(fields.date)
  const t = timeFields(fields.time)
  const day = daysFromCivil(d.year, d.month, d.day)
  const seconds = BigInt(t.hour * 3600 + t.minute * 60 + t.second)
  return day * NANOS_PER_DAY + seconds * NANOS_PER_SECOND + BigInt(t.nanosecond)
}

function localFromEpochNanoseconds(nanoseconds: bigint): LocalDateTime {
  const day = floorDiv(nanoseconds, NANOS_PER_DAY)
  const withinDay = nanoseconds - day * NANOS_PER_DAY
  const civil = civilFromDays(day)
  const secondOfDay = Number(withinDay / NANOS_PER_SECOND)
  const nanosecond = Number(withinDay % NANOS_PER_SECOND)
  const hour = (secondOfDay / 3600) | 0
  const rem = secondOfDay - hour * 3600
  const minute = (rem / 60) | 0
  const second = rem - minute * 60
  return localDateTime(
    makeDate(civil),
    makeTime({ hour, minute, second, nanosecond })
  )
}

function daysFromCivil(year: number, month: number, day: number): bigint {
  if (year >= -200_000 && year <= 200_000) {
    const adjustedYear = month <= 2 ? year - 1 : year
    const era = Math.floor(adjustedYear / 400)
    const yearOfEra = adjustedYear - era * 400
    const adjustedMonth = month + (month > 2 ? -3 : 9)
    const dayOfYear = (((153 * adjustedMonth + 2) / 5) | 0) + day - 1
    const dayOfEra =
      yearOfEra * 365 +
      ((yearOfEra / 4) | 0) -
      ((yearOfEra / 100) | 0) +
      dayOfYear
    return BigInt(era * 146097 + dayOfEra - 719468)
  }
  let adjustedYear = BigInt(year)
  if (month <= 2) adjustedYear -= 1n
  const era = floorDiv(adjustedYear, 400n)
  const yearOfEra = adjustedYear - era * 400n
  const adjustedMonth = BigInt(month + (month > 2 ? -3 : 9))
  const dayOfYear = (153n * adjustedMonth + 2n) / 5n + BigInt(day - 1)
  const dayOfEra =
    yearOfEra * 365n + yearOfEra / 4n - yearOfEra / 100n + dayOfYear
  return era * 146097n + dayOfEra - 719468n
}

function civilFromDays(days: bigint): DateFields {
  if (days >= -73_000_000n && days <= 73_000_000n) {
    const shifted = Number(days) + 719468
    const era = Math.floor(shifted / 146097)
    const dayOfEra = shifted - era * 146097
    const yearOfEra =
      ((dayOfEra -
        ((dayOfEra / 1460) | 0) +
        ((dayOfEra / 36524) | 0) -
        ((dayOfEra / 146096) | 0)) /
        365) |
      0
    let year = yearOfEra + era * 400
    const dayOfYear =
      dayOfEra -
      (365 * yearOfEra + ((yearOfEra / 4) | 0) - ((yearOfEra / 100) | 0))
    const monthPrime = ((5 * dayOfYear + 2) / 153) | 0
    const day = dayOfYear - (((153 * monthPrime + 2) / 5) | 0) + 1
    const month = monthPrime + (monthPrime < 10 ? 3 : -9)
    if (month <= 2) year += 1
    return { year, month, day }
  }
  const shifted = days + 719468n
  const era = floorDiv(shifted, 146097n)
  const dayOfEra = shifted - era * 146097n
  const yearOfEra =
    (dayOfEra - dayOfEra / 1460n + dayOfEra / 36524n - dayOfEra / 146096n) /
    365n
  let year = yearOfEra + era * 400n
  const dayOfYear =
    dayOfEra - (365n * yearOfEra + yearOfEra / 4n - yearOfEra / 100n)
  const monthPrime = (5n * dayOfYear + 2n) / 153n
  const day = dayOfYear - (153n * monthPrime + 2n) / 5n + 1n
  const month = monthPrime + (monthPrime < 10n ? 3n : -9n)
  if (month <= 2n) year += 1n
  const numericYear = Number(year)
  if (!Number.isSafeInteger(numericYear)) {
    throw new RangeError("Instant calendar year is outside the Int range")
  }
  return { year: numericYear, month: Number(month), day: Number(day) }
}

function floorDiv(value: bigint, divisor: bigint): bigint {
  const quotient = value / divisor
  const remainder = value % divisor
  return remainder < 0n ? quotient - 1n : quotient
}

function modulo(value: number, divisor: number): number {
  return ((value % divisor) + divisor) % divisor
}

function validDate(year: number, month: number, day: number): boolean {
  if (
    !Number.isSafeInteger(year) ||
    !Number.isSafeInteger(month) ||
    !Number.isSafeInteger(day)
  ) {
    return false
  }
  if (month < 1 || month > 12 || day < 1) return false
  const maxDay =
    month === 2 && leapYear(year) ? 29 : (DAYS_IN_MONTH[month - 1] ?? 0)
  return day <= maxDay
}

function leapYear(year: number): boolean {
  return (
    modulo(year, 4) === 0 &&
    (modulo(year, 100) !== 0 || modulo(year, 400) === 0)
  )
}

function makeDate(fields: DateFields): LocalDate {
  const value = Object.freeze({}) as LocalDate
  dates.set(value, Object.freeze(fields))
  return value
}

function makeTime(fields: TimeFields): LocalTime {
  const value = Object.freeze({}) as LocalTime
  times.set(value, Object.freeze(fields))
  return value
}

function makeOffset(seconds: number): UtcOffset {
  const value = Object.freeze({}) as UtcOffset
  offsets.set(value, seconds)
  return value
}

function makeOffsetDateTime(
  instant: Instant,
  offset: UtcOffset
): OffsetDateTime {
  const value = Object.freeze({}) as OffsetDateTime
  offsetDateTimes.set(value, Object.freeze({ instant, offset }))
  return value
}

function makeZonedDateTime(
  instant: Instant,
  local: LocalDateTime,
  offset: UtcOffset,
  zone: TimeZone
): ZonedDateTime {
  const value = Object.freeze({}) as ZonedDateTime
  zonedDateTimes.set(value, Object.freeze({ instant, local, offset, zone }))
  return value
}

function dateFields(value: LocalDate): DateFields {
  const fields = dates.get(value)
  if (fields === undefined) throw new TypeError("invalid LocalDate value")
  return fields
}

function timeFields(value: LocalTime): TimeFields {
  const fields = times.get(value)
  if (fields === undefined) throw new TypeError("invalid LocalTime value")
  return fields
}

function localFields(value: LocalDateTime) {
  const fields = localDateTimes.get(value)
  if (fields === undefined) throw new TypeError("invalid LocalDateTime value")
  return fields
}

function offsetSeconds(value: UtcOffset): number {
  const seconds = offsets.get(value)
  if (seconds === undefined) throw new TypeError("invalid UtcOffset value")
  return seconds
}

function offsetDateTimeFields(value: OffsetDateTime): OffsetDateTimeFields {
  const fields = offsetDateTimes.get(value)
  if (fields === undefined) throw new TypeError("invalid OffsetDateTime value")
  return fields
}

function timeZoneFields(value: TimeZone): TimeZoneFields {
  const fields = timeZones.get(value)
  if (fields === undefined) throw new TypeError("invalid TimeZone value")
  return fields
}

function zonedFields(value: ZonedDateTime): ZonedDateTimeFields {
  const fields = zonedDateTimes.get(value)
  if (fields === undefined) throw new TypeError("invalid ZonedDateTime value")
  return fields
}

function formatYear(year: number): string {
  if (year >= 1000 && year <= 9999) return String(year)
  if (year >= 0 && year < 1000) return String(year).padStart(4, "0")
  const sign = year < 0 ? "-" : "+"
  return `${sign}${String(Math.abs(year)).padStart(6, "0")}`
}

function formatOffset(seconds: number): string {
  if (seconds === 0) return "Z"
  const sign = seconds < 0 ? "-" : "+"
  const absolute = Math.abs(seconds)
  const second = absolute % 60
  return `${sign}${two((absolute / 3600) | 0)}:${two(((absolute % 3600) / 60) | 0)}${second === 0 ? "" : `:${two(second)}`}`
}

function isOffsetSign(text: string, index: number): boolean {
  const code = text.charCodeAt(index)
  return code === 43 || code === 45
}

function two(value: number): string {
  return TWO_DIGITS[value] ?? String(value).padStart(2, "0")
}

type TextShape = "date" | "time" | "dateTime" | "offsetDateTime"

/** Reads `text` again to find the first place where `shape` cannot go on. */
function textFailure<Success>(
  text: string,
  shape: TextShape
): Either<DateTimeError, Success> {
  return textFailureAt(invalidTextIndex(text, shape))
}

// Everything before the error is ASCII, so an index is also a UTF-8 offset.
function textFailureAt<Success>(
  offset: number
): Either<DateTimeError, Success> {
  return Left(InvalidDateTimeText({ offset }))
}

function invalidTextIndex(text: string, shape: TextShape): number {
  let index = 0
  // Moves past `pattern`, where `0` is any digit, and tells whether all of it
  // is there.
  const take = (pattern: string): boolean => {
    for (const expected of pattern) {
      const matches =
        expected === "0" ? digitAt(text, index) : text[index] === expected
      if (!matches) return false
      index += 1
    }
    return true
  }
  const takeDigits = (most: number): number => {
    const start = index
    while (index - start < most && digitAt(text, index)) index += 1
    return index - start
  }
  const takeSign = (): boolean => take("+") || take("-")

  if (shape !== "time") {
    if (takeSign()) {
      const negative = text.charCodeAt(index - 1) === 45
      const start = index
      if (takeDigits(text.length) < 6) return index
      if (
        isInvalidSignedYear(
          negative,
          text,
          start,
          index,
          text.charCodeAt(index) === 45
        )
      ) {
        return 0
      }
    } else if (!take("0000")) {
      return index
    }
    if (!take("-00-00")) return index
  }
  if ((shape === "dateTime" || shape === "offsetDateTime") && !take("T")) {
    return index
  }
  if (shape !== "date") {
    if (!take("00:00:00")) return index
    if (take(".") && takeDigits(9) === 0) return index
  }
  if (shape === "offsetDateTime" && !take("Z") && takeSign() && take("00")) {
    for (let field = 0; field < 2; field++) {
      if (!take(":00")) return index
      if (text.charAt(index - 2) >= "6") return index - 2
    }
  }
  return index
}

function isInvalidSignedYear(
  negative: boolean,
  text: string,
  start: number,
  end: number,
  hasDash: boolean
): boolean {
  let firstNonZero = start
  while (firstNonZero < end && text.charCodeAt(firstNonZero) === 48) {
    firstNonZero += 1
  }
  const length = end - firstNonZero
  if (hasDash && (length === 0 || (!negative && length <= 4))) return true
  return (
    length > 16 ||
    (length === 16 && text.slice(firstNonZero, end) > "9007199254740991")
  )
}

function digitAt(text: string, index: number): boolean {
  const code = text.charCodeAt(index)
  return code >= 48 && code <= 57
}
