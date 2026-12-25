import { describe, expect, test } from "bun:test"
import { awaitDeferred, make, succeed } from "../src/deferred"
import { createEffectExecution, isEffectCancellation, run } from "../src/effect"

describe("Deferred.awaitDeferred cancellation", () => {
  test("rejects immediately when awaited with an already-cancelled context", async () => {
    const deferred = await make<never, number>()({})
    const execution = createEffectExecution()
    await execution.cancel()

    let caught: unknown
    try {
      await awaitDeferred(deferred)({}, execution.context)
    } catch (error) {
      caught = error
    }
    expect(isEffectCancellation(caught)).toBe(true)
    await expect(run(succeed(42, deferred), {})).resolves.toEqual({
      kind: "success",
      value: true,
    })
  })

  test("does not retain a cancelled waiter when onCancel runs synchronously", async () => {
    const deferred = await make<never, number>()({})
    let ref: WeakRef<object> | undefined
    await (async () => {
      const marker = {}
      ref = new WeakRef(marker)
      const execution = createEffectExecution()
      await execution.cancel()
      const context = {
        ...execution.context,
        onCancel(cleanup: () => void) {
          void marker
          cleanup()
          return () => undefined
        },
      }
      let caught: unknown
      try {
        await awaitDeferred(deferred)({}, context)
      } catch (error) {
        caught = error
      }
      expect(isEffectCancellation(caught)).toBe(true)
    })()
    Bun.gc(true)
    expect(ref?.deref()).toBeUndefined()
  })
})
