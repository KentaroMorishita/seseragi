import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import { createProviderHttpClient } from "../src/provider-http-client"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"

let nextProviderId = 0

function createClient(
  sendImpl: (request: unknown) => Promise<unknown>
) {
  const provider = `test/http-client-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/http::HttpClient",
    targets: ["bun-process"],
    operations: {
      send: sendImpl,
      exchange: () => {
        throw new Error("unused")
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/http::HttpClient",
      target: "bun-process",
      module: "test:http-client",
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  return { loader, entry, provider }
}

async function runSend(
  sendImpl: (request: unknown) => Promise<unknown>,
  headers: ReadonlyArray<{ name: string; value: string }> = []
) {
  const { loader, provider } = createClient(sendImpl)
  const loaded = await loader.load(provider)
  const client = createProviderHttpClient(loaded)
  const execution = createEffectExecution()
  try {
    return await client.send(
      {
        method: "GET",
        url: "https://example.com/",
        headers,
        body: new Uint8Array(),
      },
      execution.context
    )
  } finally {
    await execution.close()
  }
}

describe("provider-http-client boundary validation", () => {
  test("rejects non-token header names and invalid header values", async () => {
    for (const badHeader of [
      { name: "bad name", value: "ok" },
      { name: "x:bad", value: "ok" },
      { name: "x\x01bad", value: "ok" },
      { name: "x-ok", value: "a\x00b" },
      { name: "x-ok", value: "a\x01b" },
      { name: "x-ok", value: "a\x1fb" },
      { name: "x-ok", value: "a\x7fb" },
      { name: "x-ok", value: "あ" },
    ]) {
      await expect(
        runSend(async () => ({
          kind: "success",
          value: { status: 200, headers: [badHeader], body: new Uint8Array() },
        }))
      ).rejects.toThrow(new TypeError("HTTP header is invalid"))
    }
  })

  test("accepts valid token names with HTAB and latin1 values", async () => {
    const result = await runSend(async () => ({
      kind: "success",
      value: {
        status: 200,
        headers: [{ name: "X-Custom_1", value: "a\tb\u00e9" }],
        body: new Uint8Array(),
      },
    }))
    expect(result.kind).toBe("success")
    if (result.kind === "success") {
      expect(result.value.headers).toEqual([
        { name: "x-custom_1", value: "a\tb\u00e9" },
      ])
    }
  })

  test("validates non-negative mismatch counts and positive body limit", async () => {
    for (const failure of [
      {
        tag: "HttpRequestLengthMismatch",
        value: { declared: -1, actual: 0 },
      },
      {
        tag: "HttpRequestLengthMismatch",
        value: { declared: 10, actual: -2 },
      },
      { tag: "HttpResponseBodyLimitExceeded", value: { limitBytes: 0 } },
      { tag: "HttpResponseBodyLimitExceeded", value: { limitBytes: -5 } },
    ]) {
      await expect(
        runSend(async () => ({ kind: "failure", failure }))
      ).rejects.toThrow(new TypeError("HTTP client failure is invalid"))
    }

    const okMismatch = await runSend(async () => ({
      kind: "failure",
      failure: {
        tag: "HttpRequestLengthMismatch",
        value: { declared: 10, actual: 0 },
      },
    }))
    expect(okMismatch.kind).toBe("failure")

    const okLimit = await runSend(async () => ({
      kind: "failure",
      failure: {
        tag: "HttpResponseBodyLimitExceeded",
        value: { limitBytes: 1 },
      },
    }))
    expect(okLimit.kind).toBe("failure")
  })
})
