import { describe, expect, test } from "bun:test"
import { createServer } from "node:net"
import type {
  ProviderFactory,
  ProviderPackageEntry,
} from "../ts/src/provider-package"
import { ProviderPackageLoader } from "../ts/src/provider-package"

type ProviderModule = Readonly<{
  provider: ProviderPackageEntry
  createProvider: ProviderFactory<undefined>
}>

const modules: Readonly<Record<string, () => Promise<ProviderModule>>> = {
  "bun/child-process": () => import("./bun/child-process"),
  "bun/clock": () => import("./bun/clock"),
  "bun/entropy": () => import("./bun/entropy"),
  "bun/filesystem": () => import("./bun/filesystem"),
  "bun/http-client": () => import("./bun/http-client"),
  "bun/http-server": () => import("./bun/http-server"),
  "bun/random": () => import("./bun/random"),
  "bun/timezones": () => import("./bun/timezones"),
  "bun/websocket-client": () => import("./bun/websocket-client"),
  "bun/websocket-server": () => import("./bun/websocket-server"),
  "node/child-process": () => import("./node/child-process"),
  "node/filesystem": () => import("./node/filesystem"),
  "node/http-client": () => import("./node/http-client"),
  "node/http-server": () => import("./node/http-server"),
  "node/websocket-client": () => import("./node/websocket-client"),
  "node/websocket-server": () => import("./node/websocket-server"),
  "postgres/pg": () => import("./postgres/pg"),
  "sqlite/bun": () => import("./sqlite/bun"),
  "workers/clock": () => import("./workers/clock"),
  "workers/entropy": () => import("./workers/entropy"),
  "workers/http-client": () => import("./workers/http-client"),
  "workers/random": () => import("./workers/random"),
  "workers/timezones": () => import("./workers/timezones"),
  "workers/websocket-client": () => import("./workers/websocket-client"),
}

/** A loader that takes its entry from the factory of `module`. */
function loaderOf(module: ProviderModule): ProviderPackageLoader {
  const { provider, service, targets } = module.createProvider
  const target = targets[0]
  if (target === undefined) throw new Error("provider has no target")
  return new ProviderPackageLoader(target, [
    {
      provider,
      service,
      target,
      module: provider,
      exportName: "provider",
      factoryExportName: "createProvider",
      loadMode: "eager",
      importModule: async () => module,
    },
  ])
}

async function freePort(): Promise<number> {
  const server = createServer()
  await new Promise<void>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve())
  )
  const address = server.address()
  await new Promise((resolve) => server.close(resolve))
  if (address === null || typeof address === "string") {
    throw new Error("port is unavailable")
  }
  return address.port
}

const answers = (port: number): Promise<boolean> =>
  fetch(`http://127.0.0.1:${port}/`).then(
    () => true,
    () => false
  )

describe("official provider factories", () => {
  for (const [name, load] of Object.entries(modules)) {
    test(`${name} has any number of instances`, async () => {
      const module = await load()
      const loaders = [loaderOf(module), loaderOf(module)]
      const entries: Array<ProviderPackageEntry> = []
      for (const loader of loaders) {
        const loaded = await loader.load(module.createProvider.provider)
        entries.push(loaded.entry)
      }
      expect(entries[0]).not.toBe(entries[1])
      expect(entries).not.toContain(module.provider)
      expect(Object.keys(entries[0] ?? {})).toEqual(
        Object.keys(module.provider)
      )
      for (const loader of loaders) await loader.shutdown()
    })
  }

  for (const name of ["bun/websocket-server", "node/websocket-server"]) {
    test(`${name} stops only its own servers`, async () => {
      const module = await modules[name]?.()
      if (module === undefined) throw new Error("module is missing")
      const loaders = [loaderOf(module), loaderOf(module)]
      const ports: Array<number> = []
      try {
        for (const loader of loaders) {
          const { entry } = await loader.load(module.createProvider.provider)
          const port = await freePort()
          const listening = await entry.listen?.({
            hostname: "127.0.0.1",
            port,
            path: "/",
            protocols: [],
            receiveBuffer: { value: 1 },
            handler: async () => undefined,
          })
          expect(listening).toMatchObject({ kind: "success" })
          ports.push(port)
        }
        const [first = 0, second = 0] = ports
        await loaders[0]?.shutdown()
        expect(await answers(first)).toBe(false)
        expect(await answers(second)).toBe(true)
      } finally {
        for (const loader of loaders) await loader.shutdown()
      }
      expect(await answers(ports[1] ?? 0)).toBe(false)
    })
  }

  test("two random generators keep their own state", async () => {
    const { createProvider } = await import("./bun/random")
    const first = await createProvider.create(undefined)
    const second = await createProvider.create(undefined)
    const read = async (entry: ProviderPackageEntry) => entry.randomBytes?.(32)
    expect(await read(first)).not.toEqual(await read(second))
  })
})
