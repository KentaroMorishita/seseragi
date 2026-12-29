import { describe, expect, test } from "bun:test"
import { spawnSync } from "node:child_process"
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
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

test("rejects non-test evidence and partial fixture names before generation", () => {
  const cwd = mkdtempSync(join(tmpdir(), "fixture-evidence-"))
  try {
    const projects = "examples/spec/fixtures/projects"
    const inventory = join(projects, "inventory.json")
    const checker = "scripts/check-project-fixtures.ts"
    mkdirSync(join(cwd, projects, "modules-cycle"), { recursive: true })
    mkdirSync(join(cwd, "scripts"))
    copyFileSync(join(root, checker), join(cwd, checker))
    writeFileSync(join(cwd, "README.md"), '"modules-cycle"')
    writeFileSync(
      join(cwd, "other.rs"),
      '#[test]\nfn check() { load("projects/modules-cycle-extra"); }'
    )
    writeFileSync(
      join(cwd, "helper.rs"),
      'fn helper() { load("modules-cycle"); }'
    )
    for (const path of [inventory, "README.md", "other.rs", "helper.rs"]) {
      writeFileSync(
        join(cwd, inventory),
        JSON.stringify({
          schema: 1,
          kind: "project-fixture-inventory",
          fixtures: {
            "modules-cycle": {
              availability: "current",
              phase: "diagnostic",
              runners: ["cli-lint"],
              evidence: [path],
            },
          },
        })
      )
      for (const args of [[], ["--write"]]) {
        const result = spawnSync("bun", [checker, ...args], {
          cwd,
          encoding: "utf8",
        })
        expect(result.status).toBe(1)
        expect(result.stderr).toContain("modules-cycle evidence")
        expect(result.stderr).toContain(path)
      }
    }
  } finally {
    rmSync(cwd, { recursive: true, force: true })
  }
})
