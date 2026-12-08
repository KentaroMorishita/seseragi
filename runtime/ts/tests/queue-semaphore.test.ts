import { describe, expect, test } from "bun:test"
import {
  attempt,
  createEffectExecution,
  EffectCancellation,
} from "../src/effect"
import * as Queue from "../src/queue"
import * as Semaphore from "../src/semaphore"

describe("Queue and Semaphore O(1) FIFO and waiter queues", () => {
  test("unbounded queue preserves FIFO order and size across compaction boundaries", async () => {
    const ctx = createEffectExecution().context
    const q = await Queue.unbounded<number>()(undefined, ctx)

    for (let i = 0; i < 200; i += 1) {
      await Queue.offer(i, q)(undefined, ctx)
    }
    expect(await Queue.size(q)(undefined, ctx)).toBe(200)

    // Drain past the compaction threshold (64) while leaving items buffered.
    for (let i = 0; i < 120; i += 1) {
      expect(await Queue.take(q)(undefined, ctx)).toBe(i)
    }
    expect(await Queue.size(q)(undefined, ctx)).toBe(80)

    // Refill and drain completely to verify head reset and order continuity.
    for (let i = 200; i < 260; i += 1) {
      expect(await Queue.tryOffer(i, q)(undefined, ctx)).toEqual({
        tag: "Right",
        value: true,
      })
    }
    expect(await Queue.size(q)(undefined, ctx)).toBe(140)

    for (let i = 120; i < 260; i += 1) {
      expect(await Queue.tryTake(q)(undefined, ctx)).toEqual({
        tag: "Right",
        value: { tag: "Just", value: i },
      })
    }
    expect(await Queue.size(q)(undefined, ctx)).toBe(0)
    expect(await Queue.tryTake(q)(undefined, ctx)).toEqual({
      tag: "Right",
      value: { tag: "Nothing" },
    })
  })

  test("bounded queue preserves waiter order, middle cancellation, pre-cancelled context, and close semantics", async () => {
    const ctx = createEffectExecution().context
    const q = await Queue.bounded<number>(1)(undefined, ctx)
    await Queue.offer(1, q)(undefined, ctx)

    const cancelExec = createEffectExecution()
    const preCancelled = createEffectExecution()
    preCancelled.cancel()

    const o2 = Promise.resolve(Queue.offer(2, q)(undefined, ctx))
    const o3 = Promise.resolve(Queue.offer(3, q)(undefined, cancelExec.context))
    const o4 = Promise.resolve(Queue.offer(4, q)(undefined, ctx))
    await expect(
      Promise.resolve(Queue.offer(99, q)(undefined, preCancelled.context))
    ).rejects.toBeInstanceOf(EffectCancellation)

    cancelExec.cancel()
    await expect(o3).rejects.toBeInstanceOf(EffectCancellation)

    expect(await Queue.take(q)(undefined, ctx)).toBe(1)
    expect(await Queue.take(q)(undefined, ctx)).toBe(2)
    expect(await Queue.take(q)(undefined, ctx)).toBe(4)
    await Promise.all([o2, o4])

    // Direct handoff to waiting takers + middle taker cancellation + close.
    const tCancelExec = createEffectExecution()
    const t1 = Promise.resolve(Queue.take(q)(undefined, ctx))
    const t2 = Promise.resolve(Queue.take(q)(undefined, tCancelExec.context))
    const t3 = Promise.resolve(attempt(Queue.take(q))(undefined, ctx))
    tCancelExec.cancel()
    await expect(t2).rejects.toBeInstanceOf(EffectCancellation)

    await Queue.offer(10, q)(undefined, ctx)
    expect(await t1).toBe(10)

    await Queue.close(q)(undefined, ctx)
    expect(await t3).toEqual({ tag: "Left", value: Queue.QueueClosed })
    expect(await attempt(Queue.offer(11, q))(undefined, ctx)).toEqual({
      tag: "Left",
      value: Queue.QueueClosed,
    })
  })

  test("semaphore preserves FIFO wakeup, middle cancellation, pre-cancelled acquire, and idempotent release", async () => {
    const ctx = createEffectExecution().context
    const sem = await Semaphore.make(1)(undefined, ctx)
    const p0 = await Semaphore.acquire(sem)(undefined, ctx)
    expect(await Semaphore.available(sem)(undefined, ctx)).toBe(0)

    const order: string[] = []
    const cancelExec = createEffectExecution()
    const preCancelled = createEffectExecution()
    preCancelled.cancel()

    const w1 = Promise.resolve(Semaphore.acquire(sem)(undefined, ctx)).then(
      (permit) => {
        order.push("w1")
        Semaphore.release(permit)(undefined, ctx)
      }
    )
    const w2 = Promise.resolve(
      Semaphore.acquire(sem)(undefined, cancelExec.context)
    )
    const w3 = Promise.resolve(Semaphore.acquire(sem)(undefined, ctx)).then(
      (permit) => {
        order.push("w3")
        // Double release must be idempotent.
        Semaphore.release(permit)(undefined, ctx)
        Semaphore.release(permit)(undefined, ctx)
      }
    )
    await expect(
      Promise.resolve(Semaphore.acquire(sem)(undefined, preCancelled.context))
    ).rejects.toBeInstanceOf(EffectCancellation)

    cancelExec.cancel()
    await expect(w2).rejects.toBeInstanceOf(EffectCancellation)

    Semaphore.release(p0)(undefined, ctx)
    await Promise.all([w1, w3])

    expect(order).toEqual(["w1", "w3"])
    expect(await Semaphore.available(sem)(undefined, ctx)).toBe(1)
  })
})
