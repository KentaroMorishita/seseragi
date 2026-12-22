import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderEntropy } from "../src/provider-entropy"
import { createProviderRandom } from "../src/provider-random"

const makeEntropy = (failure: unknown) =>
  createProviderEntropy({
    provider: "acme/entropy#e",
    service: "std/entropy::Entropy",
    entry: {
      secureBytes: async () => ({ kind: "failure", failure }),
    },
  })

const makeRandom = (failure: unknown) =>
  createProviderRandom({
    provider: "acme/random#r",
    service: "std/random::Random",
    entry: {
      algorithmId: async () => ({ kind: "success", value: "test" }),
      nextBool: async () => ({ kind: "success", value: true }),
      nextInt: async () => ({ kind: "success", value: 0 }),
      unitFloat: async () => ({ kind: "success", value: 0 }),
      intBetween: async () => ({ kind: "failure", failure }),
      chance: async () => ({ kind: "failure", failure }),
      randomBytes: async () => ({ kind: "success", value: new Uint8Array(0) }),
    },
  })

describe("provider-entropy & provider-random closed record validation (#1975)", () => {
  test("entropy rejects extra and inherited tag properties", async () => {
    const ctx = createEffectExecution().context
    const ok = await makeEntropy({ tag: "EntropyUnavailable" }).secureBytes(
      1,
      ctx
    )
    expect(ok.kind).toBe("failure")

    await expect(
      makeEntropy({ tag: "EntropyUnavailable", extra: 1 }).secureBytes(1, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ tag: "EntropyUnavailable" })
    await expect(makeEntropy(inherited).secureBytes(1, ctx)).rejects.toThrow()
  })

  test("random rejects extra and inherited range error properties", async () => {
    const ctx = createEffectExecution().context
    const ok = await makeRandom({
      tag: "EmptyRandomIntRange",
      value: { lower: 1, upperExclusive: 1 },
    }).intBetween(1, 1, ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeRandom({
        tag: "EmptyRandomIntRange",
        value: { lower: 1, upperExclusive: 1, extra: true },
      }).intBetween(1, 1, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ lower: 1 })
    inherited.upperExclusive = 1
    await expect(
      makeRandom({ tag: "EmptyRandomIntRange", value: inherited }).intBetween(
        1,
        1,
        ctx
      )
    ).rejects.toThrow()
  })
})
