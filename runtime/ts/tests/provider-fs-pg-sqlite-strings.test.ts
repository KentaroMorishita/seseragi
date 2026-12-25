import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { parse } from "../src/path"
import { providerRuntimeAbi } from "../src/provider"
import { createProviderFileSystem } from "../src/provider-filesystem"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"
import { createProviderPostgres } from "../src/provider-postgres"
import { createProviderSqlite } from "../src/provider-sqlite"

let nextProviderId = 0

function pathOf(value: string) {
  const parsed = parse(value)
  if (parsed.tag !== "Right") throw new Error(`invalid path: ${value}`)
  return parsed.value
}

async function loadService(
  service: string,
  operations: Record<string, (...args: unknown[]) => unknown>
) {
  const provider = `test/boundary-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service,
    targets: ["bun-process"],
    operations,
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service,
      target: "bun-process",
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  return await loader.load(provider)
}

describe("provider-filesystem/postgres/sqlite string and timestamp checks", () => {
  test("rejects invalid directory entry names and leading-zero timestamps", async () => {
    const execution = createEffectExecution()
    try {
      for (const badName of ["", ".", "..", "a/b", "a\0b"]) {
        const loaded = await loadService("std/fs::FileSystem", {
          openDirectory: async () => ({ kind: "success", value: { id: 1 } }),
          closeDirectory: async () => ({ kind: "success", value: undefined }),
          readDirectory: async () => ({
            kind: "success",
            value: {
              tag: "entry",
              value: {
                name: badName,
                path: "/tmp/file",
                fileType: "regular-file",
              },
            },
          }),
        })
        const fs = createProviderFileSystem(loaded)
        const opened = await fs.openDirectory(pathOf("/tmp"), execution.context)
        if (opened.kind !== "success") {
          throw new Error("expected openDirectory to succeed")
        }
        await expect(
          fs.readDirectory(opened.value, execution.context)
        ).rejects.toThrow(/filesystem directory entry is invalid/)
      }

      const badMetaLoaded = await loadService("std/fs::FileSystem", {
        metadata: async () => ({
          kind: "success",
          value: {
            fileType: "regular-file",
            sizeBytes: 10,
            modifiedNanoseconds: "000123",
            createdNanoseconds: null,
          },
        }),
      })
      const badMetaFs = createProviderFileSystem(badMetaLoaded)
      await expect(
        badMetaFs.metadata(pathOf("/tmp/file"), execution.context)
      ).rejects.toThrow(/filesystem metadata is invalid/)

      const okMetaLoaded = await loadService("std/fs::FileSystem", {
        metadata: async () => ({
          kind: "success",
          value: {
            fileType: "regular-file",
            sizeBytes: 0,
            modifiedNanoseconds: "0",
            createdNanoseconds: "1700000000000000000",
          },
        }),
      })
      const okMetaFs = createProviderFileSystem(okMetaLoaded)
      const okMeta = await okMetaFs.metadata(
        pathOf("/tmp/file"),
        execution.context
      )
      expect(okMeta.kind).toBe("success")
    } finally {
      await execution.close()
    }
  })

  test("rejects NUL in postgres connectionString and sqlite filename", async () => {
    const execution = createEffectExecution()
    try {
      const pgLoaded = await loadService("seseragi/postgres::Postgres", {
        openPool: async () => ({ kind: "success", value: { id: 1 } }),
      })
      const pg = createProviderPostgres(pgLoaded)
      expect(
        await pg.openPool(
          { connectionString: "postgres://host/db\0extra", maxConnections: 1 },
          execution.context
        )
      ).toMatchObject({
        kind: "failure",
        error: {
          tag: "DriverFailure",
          value: {
            operation: "openPool",
            code: "POSTGRES_MISUSE",
            message: "the connection string contains NUL",
          },
        },
      })

      const sqliteLoaded = await loadService("seseragi/sqlite::Sqlite", {
        openFile: async () => ({ kind: "success", value: { id: 1 } }),
      })
      const sqlite = createProviderSqlite(sqliteLoaded)
      const opened = await sqlite.openFile(
        {
          filename: "/tmp/app\0.db",
          readOnly: false,
          create: true,
          busyTimeoutMillis: 100,
        },
        execution.context
      )
      expect(opened).toMatchObject({
        kind: "failure",
        error: {
          tag: "DriverFailure",
          value: {
            operation: "openFile",
            message: "the filename contains NUL",
          },
        },
      })
    } finally {
      await execution.close()
    }
  })
})
