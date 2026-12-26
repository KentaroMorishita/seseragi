import { expect, test } from "bun:test"
import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createFileSystemProvider } from "../../providers/filesystem"
import { createEffectExecution } from "../src/effect"
import { parse, render } from "../src/path"
import { createProviderFileSystem } from "../src/provider-filesystem"
import { ProviderPackageLoader } from "../src/provider-package"

// Permissions do not hold for root, and Windows has no such modes.
const unsupported = process.platform === "win32" || process.getuid?.() === 0

test.skipIf(unsupported)(
  "canonicalize resolves an existing path that cannot be read",
  async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "canonicalize-")))
    try {
      mkdirSync(join(root, "real"))
      writeFileSync(join(root, "real/file"), "")
      mkdirSync(join(root, "real/closed"))
      writeFileSync(join(root, "real/closed/inner"), "")
      symlinkSync("real", join(root, "link"))
      symlinkSync("../link/../link/file", join(root, "real/again"))
      chmodSync(join(root, "real/file"), 0)
      chmodSync(join(root, "real/closed"), 0)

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
      const files = createProviderFileSystem(await loader.load(name))
      const { context } = createEffectExecution()
      const resolved = async (path: string) => {
        const parsed = parse(join(root, path))
        if (parsed.tag !== "Right") throw new Error("test path is invalid")
        const result = await files.canonicalize(parsed.value, context)
        return result.kind === "success" ? render(result.value) : result.kind
      }

      for (const [path, expected] of [
        ["real/file", "real/file"],
        ["link/file", "real/file"],
        ["real/again", "real/file"],
        ["link/closed", "real/closed"],
      ] as const) {
        expect(await resolved(path)).toBe(join(root, expected))
      }
      expect(await resolved("real/closed/inner")).toBe("failure")
      expect(await resolved("real/none")).toBe("failure")
      await loader.shutdown()
    } finally {
      chmodSync(join(root, "real/closed"), 0o700)
      rmSync(root, { recursive: true, force: true })
    }
  }
)
