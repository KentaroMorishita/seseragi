import { describe, expect, test } from "bun:test"
import { spawnSync } from "node:child_process"
import { join, resolve } from "node:path"

const root = resolve(import.meta.dir, "..")

describe("project fixture inventory", () => {
  test("keeps roles, product evidence and workspace policy current", async () => {
    const result = spawnSync("bun", ["scripts/check-project-fixtures.ts"], {
      cwd: root,
      encoding: "utf8",
    })

    expect(result.status).toBe(0)
    expect(result.stderr).toBe("")
    const { fixtures } = (await Bun.file(
      join(root, "examples/spec/fixtures/projects/inventory.json")
    ).json()) as { fixtures: Record<string, { availability: string }> }
    const names = Object.keys(fixtures)
    const contractOnly = names
      .filter((name) => fixtures[name]?.availability === "contract-only")
      .sort()
    expect(result.stdout).toContain(`${names.length} project fixture roles`)
    expect(result.stdout).toContain(
      `${names.length - contractOnly.length} current, ${contractOnly.length} contract-only`
    )

    // Only the sources the compiler cannot take yet are left out of the editor.
    const settings = await Bun.file(join(root, ".vscode/settings.json")).json()
    const pattern = `examples/spec/fixtures/projects/{${contractOnly.join(",")}}/**/*.ssrg`
    expect(settings).toEqual(
      contractOnly.length === 0
        ? {}
        : {
            "files.associations": { [pattern]: "plaintext" },
            "files.watcherExclude": { [pattern]: true },
          }
    )
  })
})
