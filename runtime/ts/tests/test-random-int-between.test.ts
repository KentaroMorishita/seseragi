import { expect, test } from "bun:test"
import { testEnvironment } from "../src/test"

test("test random intBetween uses exact integer arithmetic for widths above 2^53", async () => {
  const lower = -4_503_599_627_370_496
  const upper = 4_503_599_627_370_499
  // For this seed the first xorshift64 draw is 9007199254740995, equal to
  // the exact range width; f64 rounded it up to 9007199254740996 and returned
  // 4503599627370500 (>= upper).
  const { random } = testEnvironment("8718358761069700960", {
    stdout: "",
    stderr: "",
  })
  const result = await random.intBetween(lower, upper, {} as never)
  expect(result).toEqual({ kind: "success", value: lower })
})

test("test random intBetween keeps full Int range within bounds", async () => {
  const lower = -9_007_199_254_740_991
  const upper = 9_007_199_254_740_991
  const { random } = testEnvironment("42", { stdout: "", stderr: "" })
  for (let i = 0; i < 64; i += 1) {
    const result = await random.intBetween(lower, upper, {} as never)
    expect(result.kind).toBe("success")
    if (result.kind === "success") {
      expect(result.value).toBeGreaterThanOrEqual(lower)
      expect(result.value).toBeLessThan(upper)
      expect(Number.isSafeInteger(result.value)).toBe(true)
    }
  }
})
