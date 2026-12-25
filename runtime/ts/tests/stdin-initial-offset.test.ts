import { describe, expect, test } from "bun:test"
import { MAX_INT } from "../src/int"
import { serviceSuccess } from "../src/service"
import { createByteStdin } from "../src/stdin-service"
import { Nothing } from "../src/sum"

describe("createByteStdin initialOffset validation", () => {
  const source = { read: async () => serviceSuccess(Nothing) }

  test("rejects negative, fractional, non-finite, and unsafe initialOffset values", () => {
    for (const initialOffset of [
      -1,
      0.5,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
      MAX_INT + 1,
    ]) {
      expect(() => createByteStdin(source, { initialOffset })).toThrow(
        RangeError
      )
    }
  })

  test("accepts 0 and MAX_INT", () => {
    expect(() => createByteStdin(source, { initialOffset: 0 })).not.toThrow()
    expect(() =>
      createByteStdin(source, { initialOffset: MAX_INT })
    ).not.toThrow()
  })
})
