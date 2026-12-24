import { afterEach, describe, expect, test } from "bun:test"
import { execFileSync } from "node:child_process"
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { repositoryRoot, verifyReleaseCommit } from "./release-gate"

const temporaryRepositories: string[] = []

function git(root: string, ...args: string[]): string {
  return execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim()
}

async function repository(): Promise<string> {
  const root = await mkdtemp(path.join(tmpdir(), "seseragi-release-gate-"))
  temporaryRepositories.push(root)
  git(root, "init", "-b", "main")
  git(root, "config", "user.name", "Seseragi release test")
  git(root, "config", "user.email", "release-test@example.invalid")
  await writeFile(path.join(root, "fixture.txt"), "main\n")
  git(root, "add", "fixture.txt")
  git(root, "commit", "-m", "main release candidate")
  return root
}

afterEach(async () => {
  await Promise.all(
    temporaryRepositories
      .splice(0)
      .map((root) => rm(root, { recursive: true, force: true }))
  )
})

describe("release publish gate", () => {
  test("accepts the checked-out tag commit when main contains it", async () => {
    const root = await repository()
    git(root, "tag", "-a", "v0.4.0", "-m", "release v0.4.0")

    expect(verifyReleaseCommit("v0.4.0", "refs/heads/main", root)).toBe(
      git(root, "rev-parse", "HEAD")
    )
  })

  test("rejects a tag commit that is not contained in main", async () => {
    const root = await repository()
    git(root, "switch", "-c", "release-side")
    await writeFile(path.join(root, "fixture.txt"), "side\n")
    git(root, "commit", "-am", "unmerged release candidate")
    git(root, "tag", "-a", "v0.4.1", "-m", "release v0.4.1")

    expect(() =>
      verifyReleaseCommit("v0.4.1", "refs/heads/main", root)
    ).toThrow("is not contained in refs/heads/main")
  })

  test("rejects a checkout that differs from the pushed tag", async () => {
    const root = await repository()
    git(root, "tag", "-a", "v0.4.0", "-m", "release v0.4.0")
    await writeFile(path.join(root, "fixture.txt"), "newer main\n")
    git(root, "commit", "-am", "advance main")

    expect(() =>
      verifyReleaseCommit("v0.4.0", "refs/heads/main", root)
    ).toThrow("but the checked-out release commit is")
  })

  test("pins every release artifact and publish download to the gated SHA", async () => {
    const workflow = await readFile(
      path.join(repositoryRoot, ".github/workflows/release.yml"),
      "utf8"
    )
    const releaseShaExpression = [
      "$",
      "{{ needs.gate.outputs.release_sha }}",
    ].join("")
    const matrixTargetExpression = ["$", "{{ matrix.target }}"].join("")

    expect(workflow).not.toContain("release-gate-after-wasm")
    expect(workflow).not.toContain("main-source-checks.yml")
    expect(workflow).toContain("branches: [main]")
    expect(workflow).toContain("workflow_dispatch:")
    expect(workflow).toContain("cancel-in-progress: false")
    expect(workflow).toContain("bun scripts/release-promotion.ts plan")
    const tagJob =
      workflow.split("  gate:")[1]?.split("  linux-native:")[0] ?? ""
    expect(tagJob).toContain("needs: [plan, wasm-freshness]")
    expect(tagJob).toContain("if: needs.plan.outputs.should_release == 'true'")
    expect(tagJob).toContain("runs-on: ubuntu-24.04")
    expect(tagJob).toContain("bun scripts/release-contract.ts check")
    expect(tagJob).toContain("bun scripts/release-contract.ts check-tag")
    const createTag = 'git push origin "refs/tags/$RELEASE_TAG"'
    expect(tagJob).toContain(createTag)
    expect(tagJob).toContain("bun scripts/release-gate.ts check-main")
    expect(tagJob.indexOf(createTag)).toBeLessThan(
      tagJob.indexOf("bun scripts/release-gate.ts check-main")
    )
    expect(workflow).toContain(
      "wasm-freshness:\n    needs: plan\n    if: needs.plan.outputs.should_release == 'true'\n    runs-on: ubuntu-24.04"
    )
    const freshnessJob = workflow
      .split("  wasm-freshness:")[1]
      ?.split("  gate:")[0]
    expect(freshnessJob).toContain(
      ["ref: $", "{{ needs.plan.outputs.release_sha }}"].join("")
    )
    expect(freshnessJob).toContain("run: bun run check:wasm")
    expect(workflow).not.toContain("seseragi-wasm-freshness-")
    expect(workflow).toContain(
      `seseragi-release-${releaseShaExpression}-native-${matrixTargetExpression}`
    )
    expect(workflow).toContain(
      `pattern: seseragi-release-${releaseShaExpression}-*`
    )
    expect(
      workflow.match(/ref: \$\{\{ needs\.gate\.outputs\.release_sha \}\}/gu)
        ?.length
    ).toBeGreaterThanOrEqual(6)
    expect(workflow).toContain(
      "needs: [gate, install-verify, native-verify, vscode, vscode-legacy, wasm-runtime, local-web-product-e2e, linux-native]"
    )
    expect(workflow).toContain("bun scripts/package-extension.ts")
    expect(workflow).not.toContain("bun run package\n")
    expect(workflow.match(/release-gate\.ts check-main/gu)?.length).toBe(2)
    expect(workflow).toContain("bun scripts/release-readiness.ts check")
    expect(workflow).toContain("version: v0.15.0")
    expect(workflow.match(/toolchain: 1\.97\.1/gu)?.length).toBe(3)
    expect(workflow).not.toContain("VSCE_PAT")
    expect(workflow).not.toContain("vsce publish")
    expect(workflow).not.toContain("marketplace:")
    expect(workflow).toContain("target/release/seseragi-v*")
    expect(workflow).toContain("seseragi-legacy-migration-v")
    expect(workflow).toContain("scripts/install.sh\n")
    expect(workflow).toContain("scripts/install.ps1\n")
    expect(workflow).toContain(
      "cp -R apps/playground/src/wasm/pkg target/release/wasm"
    )
    expect(workflow).not.toContain(
      "./scripts/build-playground-wasm.sh target/release/wasm"
    )

    const wasmBuild = await readFile(
      path.join(repositoryRoot, "scripts/build-playground-wasm.sh"),
      "utf8"
    )
    expect(wasmBuild).toContain("--remap-path-prefix=$RUST_CARGO_HOME=/cargo")
    expect(wasmBuild).toContain("--no-opt")
  })

  test("runs the full source checks on main outside release promotion", async () => {
    const workflow = await readFile(
      path.join(repositoryRoot, ".github/workflows/main-source-checks.yml"),
      "utf8"
    )

    expect(workflow).toContain("on:\n  push:\n    branches: [main]\n\n")
    expect(workflow).toContain("runs-on: ubuntu-24.04")
    expect(workflow).toContain(["ref: $", "{{ github.sha }}"].join(""))
    const installBrowsers =
      "bunx playwright install --with-deps chromium webkit"
    const runSourceChecks =
      "run: ./scripts/check-scoped.sh release-gate-after-wasm"
    expect(workflow).toContain(installBrowsers)
    expect(workflow).toContain(runSourceChecks)
    expect(workflow.indexOf(installBrowsers)).toBeLessThan(
      workflow.indexOf(runSourceChecks)
    )
  })

  test("runs shared extension tests once alongside platform packaging", async () => {
    const workflow = await readFile(
      path.join(repositoryRoot, ".github/workflows/vscode-extension.yml"),
      "utf8"
    )

    expect(workflow).toContain("push:\n    branches: [main]\n    paths:")
    expect(workflow).toContain("name: shared extension and LSP tests")
    expect(workflow.match(/cargo test -p seseragi-lsp/gu)?.length).toBe(1)
    expect(workflow).not.toContain("needs: test")
    expect(workflow).toContain("run: bun scripts/package-extension.ts")
  })
})
