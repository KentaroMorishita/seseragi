import { expect, test } from "bun:test"
import { createRandomProvider } from "../../providers/random"
import { testEnvironment } from "../src/test"

const output = { stdout: "", stderr: "" }

test("benchmark random intBetween uses exact integer arithmetic for widths above 2^53", async () => {
  const lower = -4_503_599_627_370_496
  const upper = 4_503_599_627_370_499
  // For this seed the first xorshift64 draw is 9007199254740995, equal to
  // the exact range width; f64 rounded it up to 9007199254740996 and returned
  // 4503599627370500 (>= upper).
  const { random } = testEnvironment("8718358761069700960", output, "0")
  const result = await random.intBetween(lower, upper, {} as never)
  expect(result).toEqual({ kind: "success", value: lower })
})

test("test random intBetween keeps full Int range within bounds", async () => {
  const lower = -9_007_199_254_740_991
  const upper = 9_007_199_254_740_991
  const { random } = testEnvironment("42", output)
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

test("test random draws what the standard provider draws for the same seed", async () => {
  for (const seed of ["0", "42", "-1", "9223372036854775807"]) {
    const operations = createRandomProvider(() =>
      BigInt(seed)
    ) as unknown as Record<
      string,
      (input: unknown) => Promise<{ value: unknown }>
    >
    const { random } = testEnvironment(seed, output)
    const context = {} as never
    const standard = async (name: string, input?: unknown) =>
      (await operations[name]?.(input))?.value
    for (let round = 0; round < 8; round += 1) {
      expect(await random.algorithmId(context)).toBe(
        (await standard("algorithmId")) as string
      )
      expect(await random.nextInt(context)).toBe(
        (await standard("nextInt")) as number
      )
      expect(await random.nextBool(context)).toBe(
        (await standard("nextBool")) as boolean
      )
      expect(await random.unitFloat(context)).toBe(
        (await standard("unitFloat")) as number
      )
      for (const [lower, upperExclusive] of [
        [-3, 7],
        // Rejects about a third of the draws.
        [0, 6_004_799_503_160_661],
        [-9_007_199_254_740_991, 9_007_199_254_740_991],
      ] as const) {
        expect(
          await random.intBetween(lower, upperExclusive, context)
        ).toMatchObject({
          value: await standard("intBetween", { lower, upperExclusive }),
        })
      }
      for (const probability of [0, 0.5, 1]) {
        expect(await random.chance(probability, context)).toMatchObject({
          value: await standard("chance", probability),
        })
      }
      for (const size of [1, 8, 13]) {
        const bytes = (await standard("randomBytes", size)) as Uint8Array
        expect(
          Array.from(
            (await random.randomBytes(size as never, context)) as never
          )
        ).toEqual(Array.from(bytes))
      }
      expect(await random.chooseIndex(5, context)).toBe(
        (await standard("chooseIndex", 5)) as number
      )
      expect(await random.shuffleIndices(9, context)).toEqual(
        (await standard("shuffleIndices", 9)) as number[]
      )
    }
  }
})
