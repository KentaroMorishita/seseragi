import { describe, expect, test } from "bun:test"
import {
  EffectCancellation,
  type EffectContext,
  fail,
  run,
} from "../../../runtime/ts/src/effect"
import {
  exchange,
  type HttpClient,
  HttpConnectionFailure,
  HttpRequestBodyFailure,
  type HttpUrl,
  parseUrl,
  post,
  request,
  streamBody,
} from "../../../runtime/ts/src/http-client"
import { fromEffect, runCollect } from "../../../runtime/ts/src/stream"

const parsed = parseUrl("http://example.test/")
if (parsed.tag === "Left") throw new Error("expected a URL")
const upload = request(post, parsed.value as HttpUrl)

/** Pulls the body once and reports its rejection, as the providers do. */
function client(end: (cause: unknown) => unknown, closed: string[] = []) {
  return Object.freeze({
    async send() {
      throw new Error("exchange must not use send")
    },
    exchange(_request, body) {
      return {
        async pull() {
          try {
            await body.pull()
          } catch (cause) {
            throw end(cause)
          }
          throw end(undefined)
        },
        async close() {
          closed.push("closed")
          await body.cancel()
        },
      }
    },
  }) as HttpClient
}

const bodyFailure = (cause: unknown) =>
  HttpRequestBodyFailure(cause instanceof Error ? cause.message : "failed")

const collect = (
  body: (_: unknown, context: EffectContext) => Promise<never>,
  httpClient: HttpClient
) =>
  run(runCollect(exchange(streamBody(fromEffect(body as never)), upload)), {
    httpClient,
  } as never)

describe("exchange body", () => {
  test("a defect of the body stays a defect and closes the exchange", async () => {
    const defect = new RangeError("division by zero")
    const closed: string[] = []
    await expect(
      collect(
        async () => {
          throw defect
        },
        client(bodyFailure, closed)
      )
    ).rejects.toBe(defect)
    expect(closed).toEqual(["closed"])
  })

  test("a failure of the body is Left", async () => {
    const result = await collect(fail("boom") as never, client(bodyFailure))
    expect(result).toEqual({
      kind: "failure",
      error: { tag: "Left", value: "boom" },
    } as never)
  })

  test("a body cancelled from inside is a failure of the request", async () => {
    const result = await collect(async () => {
      throw new EffectCancellation()
    }, client(bodyFailure))
    expect(result).toEqual({
      kind: "failure",
      error: {
        tag: "Right",
        value: {
          tag: "HttpRequestBodyFailure",
          value: "effect execution cancelled",
        },
      },
    } as never)
  })

  test("only an HttpError of the client is Right", async () => {
    const body = async () => new Uint8Array([1]) as never
    const failure = HttpConnectionFailure("reset")
    expect(
      await collect(
        body,
        client(() => failure)
      )
    ).toEqual({
      kind: "failure",
      error: { tag: "Right", value: failure },
    } as never)
    const defect = new Error("the provider broke its contract")
    await expect(
      collect(
        body,
        client(() => defect)
      )
    ).rejects.toBe(defect)
  })
})
