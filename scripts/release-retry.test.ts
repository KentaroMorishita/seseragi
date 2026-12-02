import { describe, expect, test } from "bun:test"
import { readFile } from "node:fs/promises"
import path from "node:path"
import {
  decideReleaseRetry,
  maxReleaseAttempts,
  type ReleaseJob,
  type ReleaseRun,
  waitForAttempt,
} from "./release-retry"

const repositoryRoot = path.resolve(import.meta.dir, "..")

const notAcquired =
  "The job was not acquired by Runner of type hosted even after multiple attempts"

function run(overrides: Partial<ReleaseRun> = {}): ReleaseRun {
  return {
    id: 7,
    status: "completed",
    conclusion: "failure",
    attempt: 1,
    ...overrides,
  }
}

function job(
  name: string,
  conclusion: string | null,
  annotations: string[] = []
): ReleaseJob {
  return { id: name.length, name, conclusion, annotations }
}

const passed = [
  job("gate", "success"),
  job("native (darwin-x64)", "success"),
  job("publish", "skipped"),
]

describe("release retry", () => {
  test("re-runs a release whose only failures never got a runner", () => {
    expect(
      decideReleaseRetry(run(), [
        ...passed,
        job("native (darwin-arm64)", "cancelled", [notAcquired]),
        job("vscode (darwin-arm64)", "cancelled", [
          "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.",
          notAcquired,
        ]),
      ])
    ).toEqual({
      action: "rerun",
      runId: 7,
      jobs: ["native (darwin-arm64)", "vscode (darwin-arm64)"],
    })
  })

  test("leaves a failed build or test for a fix", () => {
    expect(
      decideReleaseRetry(run(), [
        ...passed,
        job("native (darwin-arm64)", "cancelled", [notAcquired]),
        job("local-web-product-e2e", "failure"),
      ])
    ).toEqual({ action: "skip", reason: "job-failed" })
  })

  test("leaves a job that was cancelled for another reason", () => {
    expect(
      decideReleaseRetry(run({ conclusion: "cancelled" }), [
        ...passed,
        job("native (darwin-arm64)", "cancelled", [
          "The operation was canceled.",
        ]),
      ])
    ).toEqual({ action: "skip", reason: "job-failed" })
  })

  test("waits for a run in progress and ignores a run that succeeded", () => {
    expect(decideReleaseRetry(run({ status: "in_progress" }), [])).toEqual({
      action: "skip",
      reason: "in-progress",
    })
    expect(decideReleaseRetry(run({ conclusion: "success" }), passed)).toEqual({
      action: "skip",
      reason: "succeeded",
    })
    expect(decideReleaseRetry(undefined, [])).toEqual({
      action: "skip",
      reason: "no-run",
    })
  })

  test("stops after the last allowed attempt", () => {
    const missed = [job("native (darwin-arm64)", "cancelled", [notAcquired])]
    expect(
      decideReleaseRetry(run({ attempt: maxReleaseAttempts - 1 }), missed)
        .action
    ).toBe("rerun")
    expect(
      decideReleaseRetry(run({ attempt: maxReleaseAttempts }), missed)
    ).toEqual({ action: "skip", reason: "attempts-exhausted" })
  })

  test("does nothing when no job failed", () => {
    expect(
      decideReleaseRetry(run({ conclusion: "cancelled" }), passed)
    ).toEqual({ action: "skip", reason: "nothing-failed" })
  })

  test("waits for the re-run attempt to finish", async () => {
    const polls = [
      run({ attempt: 1 }),
      run({ attempt: 2, status: "queued", conclusion: null }),
      run({ attempt: 2, status: "in_progress", conclusion: null }),
      run({ attempt: 2 }),
    ]
    let calls = 0
    const finished = await waitForAttempt(
      () => polls[calls++],
      7,
      1,
      async () => {}
    )
    expect(finished).toBe(true)
    expect(calls).toBe(4)
  })

  test("stops waiting when a newer release run appears", async () => {
    const polls = [
      run({ attempt: 2, status: "in_progress", conclusion: null }),
      run({ id: 8, status: "queued", conclusion: null }),
    ]
    let calls = 0
    expect(
      await waitForAttempt(
        () => polls[calls++],
        7,
        1,
        async () => {}
      )
    ).toBe(false)
  })

  test("runs after each release and on a schedule", async () => {
    const workflow = await readFile(
      path.join(repositoryRoot, ".github/workflows/release-retry.yml"),
      "utf8"
    )
    expect(workflow).toContain("workflows: [Seseragi release]")
    expect(workflow).toContain("schedule:")
    expect(workflow).toContain("actions: write")
    expect(workflow).toContain("checks: read")
    expect(workflow).toContain("timeout-minutes: 330")
    expect(workflow).toContain(
      'bun scripts/release-retry.ts --repo "$GITHUB_REPOSITORY"'
    )
  })

  test("never moves the Homebrew tap back to an older version", async () => {
    const workflow = await readFile(
      path.join(repositoryRoot, ".github/workflows/release.yml"),
      "utf8"
    )
    const publish = workflow.split("  homebrew-publish:")[1] ?? ""
    expect(publish).toContain("sort -V")
    expect(publish.indexOf("sort -V")).toBeLessThan(
      publish.indexOf("cp ../formula/seseragi.rb")
    )
  })
})
