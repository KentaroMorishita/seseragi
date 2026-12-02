// Re-runs the newest release workflow run when its only failures are jobs that
// GitHub never gave a hosted runner. macOS arm64 runners are sometimes short,
// and one such job skips `publish` or `homebrew-publish` for that version.

export const releaseWorkflow = "release.yml"
export const maxReleaseAttempts = 4
export const notAcquiredMessage = "was not acquired by Runner"

export type ReleaseRun = Readonly<{
  id: number
  status: string
  conclusion: string | null
  attempt: number
}>

export type ReleaseJob = Readonly<{
  id: number
  name: string
  conclusion: string | null
  annotations: ReadonlyArray<string>
}>

export type ReleaseRetryDecision =
  | Readonly<{ action: "rerun"; runId: number; jobs: ReadonlyArray<string> }>
  | Readonly<{
      action: "skip"
      reason:
        | "no-run"
        | "in-progress"
        | "succeeded"
        | "attempts-exhausted"
        | "nothing-failed"
        | "job-failed"
    }>

const passingConclusions = new Set(["success", "skipped", "neutral"])

export function wasNotAcquired(job: ReleaseJob): boolean {
  return (
    job.conclusion === "cancelled" &&
    job.annotations.some((message) => message.includes(notAcquiredMessage))
  )
}

// Only the newest run is considered. A newer push to main starts a run that
// releases the version on main at that time, and release-promotion resumes a
// tagged version whose release is missing.
export function decideReleaseRetry(
  run: ReleaseRun | undefined,
  jobs: ReadonlyArray<ReleaseJob>
): ReleaseRetryDecision {
  if (run === undefined) return { action: "skip", reason: "no-run" }
  if (run.status !== "completed")
    return { action: "skip", reason: "in-progress" }
  if (run.conclusion === "success")
    return { action: "skip", reason: "succeeded" }
  if (run.attempt >= maxReleaseAttempts) {
    return { action: "skip", reason: "attempts-exhausted" }
  }
  const failed = jobs.filter(
    (job) => job.conclusion === null || !passingConclusions.has(job.conclusion)
  )
  if (failed.length === 0) return { action: "skip", reason: "nothing-failed" }
  // A failed build or test needs a fix, not another attempt.
  if (!failed.every(wasNotAcquired)) {
    return { action: "skip", reason: "job-failed" }
  }
  return { action: "rerun", runId: run.id, jobs: failed.map((job) => job.name) }
}

function gh(args: string[]): string {
  const result = Bun.spawnSync(["gh", ...args], {
    stdout: "pipe",
    stderr: "pipe",
  })
  if (result.exitCode !== 0) {
    throw new Error(
      `release retry: gh ${args.join(" ")} failed: ${result.stderr.toString().trim() || `exit ${result.exitCode}`}`
    )
  }
  return result.stdout.toString()
}

function ghJson<T>(path: string): T {
  return JSON.parse(gh(["api", path])) as T
}

type RunsResponse = {
  workflow_runs: Array<{
    id: number
    status: string
    conclusion: string | null
    run_attempt: number
  }>
}

type JobsResponse = {
  jobs: Array<{ id: number; name: string; conclusion: string | null }>
}

function newestRun(repository: string): ReleaseRun | undefined {
  const response = ghJson<RunsResponse>(
    `repos/${repository}/actions/workflows/${releaseWorkflow}/runs?branch=main&per_page=1`
  )
  const run = response.workflow_runs[0]
  if (run === undefined) return undefined
  return {
    id: run.id,
    status: run.status,
    conclusion: run.conclusion,
    attempt: run.run_attempt,
  }
}

function latestJobs(repository: string, runId: number): ReleaseJob[] {
  const response = ghJson<JobsResponse>(
    `repos/${repository}/actions/runs/${runId}/jobs?filter=latest&per_page=100`
  )
  return response.jobs.map((job) => ({
    id: job.id,
    name: job.name,
    conclusion: job.conclusion,
    // Annotations explain why a job was cancelled; only cancelled jobs need them.
    annotations:
      job.conclusion === "cancelled"
        ? ghJson<Array<{ message: string }>>(
            `repos/${repository}/check-runs/${job.id}/annotations`
          ).map((annotation) => annotation.message)
        : [],
  }))
}

const pollInterval = 60_000

// Waits until the re-run attempt finishes. Returns false when a newer run
// appears, because that run releases the version on main instead.
export async function waitForAttempt(
  poll: () => ReleaseRun | undefined,
  runId: number,
  attempt: number,
  sleep: () => Promise<void> = () => Bun.sleep(pollInterval)
): Promise<boolean> {
  for (;;) {
    await sleep()
    const run = poll()
    if (run?.id !== runId) return false
    if (run.attempt > attempt && run.status === "completed") return true
  }
}

async function main(): Promise<void> {
  const repositoryIndex = process.argv.indexOf("--repo")
  const repository = process.argv[repositoryIndex + 1]
  if (repositoryIndex < 0 || repository === undefined) {
    throw new Error("usage: release-retry.ts --repo <owner/name>")
  }
  // A re-run started with the workflow token does not trigger workflow_run,
  // and scheduled runs can start hours late, so this job waits for each
  // re-run and decides again.
  for (;;) {
    const run = newestRun(repository)
    const decision = decideReleaseRetry(
      run,
      run === undefined ? [] : latestJobs(repository, run.id)
    )
    console.log(JSON.stringify(decision))
    if (run === undefined || decision.action !== "rerun") return
    // A run queued meanwhile would be the one to finish the release.
    if (newestRun(repository)?.id !== decision.runId) {
      console.log(JSON.stringify({ action: "skip", reason: "newer-run" }))
      return
    }
    gh([
      "run",
      "rerun",
      String(decision.runId),
      "--failed",
      "--repo",
      repository,
    ])
    if (
      !(await waitForAttempt(() => newestRun(repository), run.id, run.attempt))
    ) {
      console.log(JSON.stringify({ action: "skip", reason: "newer-run" }))
      return
    }
  }
}

if (import.meta.main) {
  await main()
}
