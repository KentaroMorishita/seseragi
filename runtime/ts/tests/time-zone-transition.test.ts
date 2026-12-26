import { expect, test } from "bun:test"
import * as time from "../src/time"
import { bundledTimeZoneDatabaseVersion } from "../src/timezone-rules.js"

for (const [name, utc, expected] of [
  [
    "Pacific/Kwajalein",
    "1969-09-30T12:59:59.999999999Z",
    "1969-09-30T23:59:59.999999999",
  ],
  ["Pacific/Kwajalein", "1969-09-30T13:00:00Z", "1969-09-30T01:00:00"],
  ["America/New_York", "1969-04-27T06:59:59.5Z", "1969-04-27T01:59:59.5"],
  ["America/New_York", "1969-04-27T07:00:00Z", "1969-04-27T03:00:00"],
] as const) {
  test(`atTimeZone in ${name} at ${utc}`, () => {
    const parsed = time.parseOffsetDateTime(utc)
    if (parsed.tag !== "Right") throw new Error(utc)
    const zone = time.createTimeZone(name, bundledTimeZoneDatabaseVersion())
    const zoned = time.atTimeZone(time.offsetInstant(parsed.value), zone)
    expect(time.formatLocalDateTime(time.zonedLocalDateTime(zoned))).toBe(
      expected
    )
  })
}
