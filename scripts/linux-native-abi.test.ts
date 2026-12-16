import { expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import {
  assertGlibcVersions,
  assertNativeBuildIdentity,
} from "./linux-native-abi"
import contract from "./linux-native-contract.json"

test("compares required GLIBC versions numerically and fails closed", () => {
  expect(
    assertGlibcVersions(
      "Name: GLIBC_2.2.5 Flags: none\nName: GLIBC_2.34 Flags: none\nName: GCC_3.0"
    )
  ).toEqual(["GLIBC_2.2.5", "GLIBC_2.34"])
  for (const version of [
    "GLIBC_2.35",
    "GLIBC_2.39",
    "GLIBC_2.100",
    "GLIBC_3.0",
    "GLIBC_2.34.1",
    "GLIBC_PRIVATE",
    "GLIBC_ABI_DT_RELR",
  ]) {
    expect(() => assertGlibcVersions(`Name: ${version} Flags: none`)).toThrow()
  }
  expect(() => assertGlibcVersions("no requirements")).toThrow()
  expect(contract.imageDigest).toMatch(/^sha256:[a-f0-9]{64}$/u)
})

// Stands in for docker: pulls only from the repositories in PULLABLE, and
// records every call.
const fakeEngine = `#!/usr/bin/env bash
echo "$*" >> "$ENGINE_LOG"
if [[ "$1" == run ]]; then exit "$RUN_EXIT"; fi
for repository in $PULLABLE; do
  if [[ "$4" == "$repository@"* ]]; then exit 0; fi
done
echo 'toomanyrequests' >&2
exit 1
`

function runWithFakeEngine(pullable: ReadonlyArray<string>, runExit = 0) {
  const directory = mkdtempSync(join(tmpdir(), "seseragi-linux-native-"))
  try {
    const engine = join(directory, "engine")
    const log = join(directory, "calls.log")
    writeFileSync(engine, fakeEngine, { mode: 0o755 })
    const result = Bun.spawnSync(
      ["bash", "scripts/linux-native.sh", "verify", "archive.tar.gz"],
      {
        cwd: new URL("..", import.meta.url).pathname,
        env: {
          ...process.env,
          CONTAINER_ENGINE: engine,
          ENGINE_LOG: log,
          LINUX_NATIVE_PULL_RETRY_SECONDS: "0",
          PULLABLE: pullable.join(" "),
          RUN_EXIT: String(runExit),
        },
        stdout: "pipe",
        stderr: "pipe",
      }
    )
    const calls = readFileSync(log, "utf8").trim().split("\n")
    return {
      exitCode: result.exitCode,
      pulls: calls.filter((call) => call.startsWith("pull ")),
      runs: calls.filter((call) => call.startsWith("run ")),
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}

const pullOf = (repository: string) =>
  `pull --platform linux/amd64 ${repository}@${contract.imageDigest}`

test("pulls the same digest from the next repository when one refuses", () => {
  const [first, second] = contract.imageRepositories
  const result = runWithFakeEngine([second])
  expect(result.exitCode).toBe(0)
  expect(result.pulls).toEqual([pullOf(first), pullOf(second)])
  expect(result.runs).toHaveLength(1)
  expect(result.runs[0]).toContain(
    `--pull=never ${second}@${contract.imageDigest} bash scripts/linux-native-container.sh verify archive.tar.gz`
  )
})

test("gives up after three rounds when no repository serves the image", () => {
  const result = runWithFakeEngine([])
  const round = contract.imageRepositories.map(pullOf)
  expect(result.exitCode).toBe(1)
  expect(result.pulls).toEqual([...round, ...round, ...round])
  expect(result.runs).toEqual([])
})

test("keeps the exit code of a failed container run without retrying it", () => {
  const [first] = contract.imageRepositories
  const result = runWithFakeEngine([first], 7)
  expect(result.exitCode).toBe(7)
  expect(result.pulls).toEqual([pullOf(first)])
  expect(result.runs).toHaveLength(1)
})

test("release cannot bypass downloaded baseline smoke or rebuild a separate Linux VSIX LSP", () => {
  const release = readFileSync(
    new URL("../.github/workflows/release.yml", import.meta.url),
    "utf8"
  )
  const linux = readFileSync(
    new URL("../.github/workflows/linux-native.yml", import.meta.url),
    "utf8"
  )
  expect(release).toContain("local-web-product-e2e, linux-native]")
  expect(release).not.toContain("target: linux-x64")
  expect(linux).toContain("actions/download-artifact@v4")
  // biome-ignore lint/suspicious/noTemplateCurlyInString: literal Bash array expansion
  expect(linux).toContain('bash scripts/linux-native.sh verify "${args[@]}"')
  // biome-ignore lint/suspicious/noTemplateCurlyInString: literal Bash array expansion
  expect(linux).toContain('bun scripts/linux-native-smoke.ts "${args[@]}"')
  expect(linux).toContain(
    'SESERAGI_LSP_BINARY="$PWD/target/linux-native/x86_64-unknown-linux-gnu/release/seseragi-lsp"'
  )
})

test("compares build identity while accepting optional development tag encodings", () => {
  const metadata = {
    version: "1.0.0",
    commit: "abcdef",
    channel: "development",
    dirty: false,
    target: "x86_64-unknown-linux-gnu",
  }
  assertNativeBuildIdentity({ ...metadata, releaseTag: null }, metadata)
  assertNativeBuildIdentity(
    { ...metadata, releaseTag: "v1.0.0" },
    { ...metadata, releaseTag: "v1.0.0" }
  )
  for (const field of [
    "version",
    "commit",
    "channel",
    "dirty",
    "target",
    "releaseTag",
  ]) {
    expect(() =>
      assertNativeBuildIdentity(metadata, { ...metadata, [field]: "different" })
    ).toThrow(`mismatch: ${field}`)
  }
  expect(() => assertNativeBuildIdentity({}, {})).toThrow()
})
