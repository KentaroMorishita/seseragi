import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import { createProviderHttpServer } from "../src/provider-http-server"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"

let nextProviderId = 0

async function runListen(hostname?: string) {
  const provider = `test/http-server-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/http/server::HttpServer",
    targets: ["bun-process"],
    operations: {
      async listen(input) {
        const { hostname } = input as { hostname?: string }
        const refused = [...(hostname ?? "")].some(
          (character) => character <= " " || character === "\u007f"
        )
        if (refused) {
          return {
            kind: "failure",
            failure: {
              tag: "HttpServerUnavailable",
              message: "invalid hostname",
            },
          }
        }
        return { kind: "success", value: { id: 1 } }
      },
      async close() {
        return { kind: "success", value: undefined }
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/http/server::HttpServer",
      target: "bun-process",
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  const server = createProviderHttpServer(loaded)
  const execution = createEffectExecution()
  try {
    return await server.listen(
      {
        port: 0,
        ...(hostname === undefined ? {} : { hostname }),
        handler: async () => ({
          status: 200,
          headers: [],
          body: new Uint8Array(),
        }),
      },
      execution.context
    )
  } finally {
    await execution.close()
  }
}

describe("provider-http-server hostname validation", () => {
  test("rejects empty, untrimmed, whitespace, and control-character hostnames", async () => {
    for (const bad of [
      "",
      " 127.0.0.1",
      "localhost ",
      "localhost\u{feff}",
      "\u{feff}localhost",
      "127.0.0.1\u0000bad",
      "local\r\nhost",
      "local host",
      "127.0.0.1\thost",
      "host\u007fname",
    ]) {
      await expect(runListen(bad)).rejects.toThrow(
        /HTTP server options are invalid/
      )
    }
  })

  test("accepts valid hostnames and omitted hostname", async () => {
    expect((await runListen()).kind).toBe("success")
    expect((await runListen("127.0.0.1")).kind).toBe("success")
    expect((await runListen("127.0.0.1\u{85}")).kind).toBe("success")
    expect((await runListen("::1")).kind).toBe("success")
  })
})
