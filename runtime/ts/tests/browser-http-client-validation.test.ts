import { describe, expect, test } from "bun:test"
import { createBrowserHttpClientProvider } from "../src/browser/provider-http-client"

const noopObserver = {
  next() {},
  complete() {},
  failure() {},
  defect() {},
}

const emptyBody = {
  pull: async () => ({ done: true as const, value: undefined }),
  cancel: async () => {},
}

describe("browser/provider-http-client validation", () => {
  test("rejects empty url in send and exchange", async () => {
    const provider = createBrowserHttpClientProvider(async () => {
      throw new Error("fetch should not be called")
    })
    await expect(
      provider.send!({
        method: "GET",
        url: "",
        headers: [],
        body: new Uint8Array(),
      })
    ).rejects.toThrow(new TypeError("HTTP request is invalid"))
    expect(() =>
      provider.exchange!(
        {
          method: "GET",
          url: "",
          headers: [],
        },
        noopObserver,
        emptyBody
      )
    ).toThrow(new TypeError("HTTP stream request is invalid"))
  })

  test("rejects invalid header entries in exchange", () => {
    const provider = createBrowserHttpClientProvider(async () => {
      throw new Error("fetch should not be called")
    })
    for (const badHeaders of [
      [null],
      [{ name: "x-test", value: 123 }],
      [{ name: 42, value: "ok" }],
    ]) {
      expect(() =>
        provider.exchange!(
          {
            method: "GET",
            url: "https://example.com/",
            headers: badHeaders,
          },
          noopObserver,
          emptyBody
        )
      ).toThrow(new TypeError("HTTP request header is invalid"))
    }
  })

  test("rejects negative, fractional, or NaN knownLength synchronously", () => {
    const provider = createBrowserHttpClientProvider(async () => {
      throw new Error("fetch should not be called")
    })
    for (const knownLength of [-1, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() =>
        provider.exchange!(
          {
            method: "POST",
            url: "https://example.com/",
            headers: [],
          },
          noopObserver,
          { ...emptyBody, knownLength }
        )
      ).toThrow(new TypeError("HTTP request body length is invalid"))
    }
  })

  /** Like workerd: a body that fails ends the request instead of failing it. */
  const swallowing: typeof fetch = (async (
    _url: unknown,
    init: RequestInit
  ) => {
    const signal = init.signal as AbortSignal
    const reader = (init.body as ReadableStream<Uint8Array>).getReader()
    try {
      while (!(await reader.read()).done) {}
    } catch {}
    signal.throwIfAborted()
    return new Response("stored")
  }) as never

  const exchanged = async (
    fetchHost: typeof fetch,
    pull: () => Promise<
      { done: true; value: undefined } | { done: false; value: Uint8Array }
    >
  ) => {
    const events: Array<string> = []
    const ended = Promise.withResolvers<void>()
    const subscription = createBrowserHttpClientProvider(fetchHost).exchange!(
      { method: "POST", url: "https://example.com/", headers: [] },
      {
        next: (event: { kind: string }) => events.push(event.kind),
        complete: () => {
          events.push("complete")
          ended.resolve()
        },
        failure: () => {
          events.push("failure")
          ended.resolve()
        },
        defect: () => ended.resolve(),
      },
      { pull, cancel: async () => {} }
    ) as {
      demand: (count: number) => Promise<void>
      unsubscribe: () => Promise<void>
    }
    await subscription.demand(5)
    await ended.promise
    return { events, subscription }
  }

  test("aborts the request when its streaming body fails", async () => {
    let pulls = 0
    const { events, subscription } = await exchanged(swallowing, async () => {
      pulls += 1
      if (pulls > 1) throw new Error("boom")
      return { done: false, value: new Uint8Array([97]) }
    })
    expect(events).toEqual(["failure"])
    await subscription.unsubscribe()
  })

  test("keeps a complete response when the body fails after it", async () => {
    let signal: AbortSignal | undefined
    const failing = Promise.withResolvers<never>()
    const early: typeof fetch = (async (_url: unknown, init: RequestInit) => {
      signal = init.signal as AbortSignal
      return new Response("early")
    }) as never
    const { events, subscription } = await exchanged(
      early,
      () => failing.promise
    )
    expect(events).toEqual(["ResponseStarted", "ResponseBodyChunk", "complete"])
    failing.reject(new Error("late"))
    await Bun.sleep(1)
    expect(signal?.aborted).toBe(false)
    expect(events.at(-1)).toBe("complete")
    await subscription.unsubscribe()
  })
})
