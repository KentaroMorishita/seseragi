import { describe, expect, test } from "bun:test"
import { awaitDeferred, make, succeed } from "../src/deferred"
import { createEffectExecution, isEffectCancellation, run } from "../src/effect"

describe("Deferred.awaitDeferred cancellation", () => {
  test("does not retain cancelled waiters when called directly with an already-cancelled context", async () => {
    const deferred = await make<never, number>()({})

    async function awaitCancelled(): Promise<WeakRef<object>> {
      const marker = { tag: "cancelled-waiter" }
      const execution = createEffectExecution()
      await execution.cancel()
      const context = {
        ...execution.context,
        onCancel(cleanup: () => void) {
          cleanup()
          return () => marker
        },
      }
      let caught: unknown
      try {
        await awaitDeferred(deferred)({}, context)
      } catch (error) {
        caught = error
      }
      expect(isEffectCancellation(caught)).toBe(true)
      return new WeakRef(marker)
    }

    const refs: Array<WeakRef<object>> = []
    for (let index = 0; index < 20; index += 1) {
      refs.push(await awaitCancelled())
    }
    await new Promise((resolve) => setTimeout(resolve, 20))
    Bun.gc(true)
    await new Promise((resolve) => setTimeout(resolve, 20))
    Bun.gc(true)

    const alive = refs.filter((ref) => ref.deref() !== undefined).length
    // Without `if (waiter.active)`, all 20 markers stay retained by `deferred`.
    expect(alive).toBeLessThan(5)
    await expect(run(succeed(42, deferred), {})).resolves.toEqual({
      kind: "success",
      value: true,
    })
  })
})
