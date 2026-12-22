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
})
