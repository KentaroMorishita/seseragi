import { expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { open } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createFileSystemProvider } from "../../providers/filesystem"
import { createEffectExecution, run } from "../src/effect"
import * as fs from "../src/filesystem"
import { parse } from "../src/path"
import { createProviderFileSystem } from "../src/provider-filesystem"
import { ProviderPackageLoader } from "../src/provider-package"

test("only an atomic write waits for the disk", async () => {
  const root = mkdtempSync(join(tmpdir(), "sync-"))
  const probe = await open(join(root, "probe"), "w")
  const handles = Object.getPrototypeOf(probe) as { sync: () => Promise<void> }
  await probe.close()
  const sync = handles.sync
  let syncs = 0
  handles.sync = function (this: unknown) {
    syncs += 1
    return sync.call(this)
  }
  try {
    const name = "seseragi/runtime-bun#filesystem"
    const loader = new ProviderPackageLoader("bun-process", [
      {
        provider: name,
        service: "std/fs::FileSystem",
        target: "bun-process",
        module: "test:filesystem",
        exportName: "default",
        importModule: async () => ({
          default: createFileSystemProvider(name, "bun-process"),
        }),
      },
    ])
    const environment = {
      fileSystem: createProviderFileSystem(await loader.load(name)),
    }
    const path = parse(join(root, "file"))
    if (path.tag !== "Right") throw new Error("test path is invalid")
    const bytes = new TextEncoder().encode("ab")
    const { context } = createEffectExecution()
    const written = async (effect: unknown): Promise<string> => {
      const result = await run(effect as never, environment as never, context)
      expect(result).toMatchObject({ kind: "success" })
      return readFileSync(join(root, "file"), "utf8")
    }

    expect(
      await written(fs.writeBytes(fs.Replace, bytes as never, path.value))
    ).toBe("ab")
    expect(
      await written(fs.writeBytes(fs.Append, bytes as never, path.value))
    ).toBe("abab")
    expect(syncs).toBe(0)
    expect(await written(fs.writeAtomic(bytes as never, path.value))).toBe("ab")
    expect(syncs).toBe(1)
    await loader.shutdown()
  } finally {
    handles.sync = sync
    rmSync(root, { recursive: true, force: true })
  }
})
