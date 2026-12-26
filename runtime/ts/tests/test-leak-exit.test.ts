import { expect, test } from "bun:test"
import path from "node:path"

const runtimeSrc = path.resolve(import.meta.dir, "../src")

test("runTestModules exits after flushing output when a yielding cleanup leaks", async () => {
  const script = `
    import { runTestModules, test, timeout } from ${JSON.stringify(path.join(runtimeSrc, "test.ts"))}
    import { ensuring, flatMap, yieldNow } from ${JSON.stringify(path.join(runtimeSrc, "effect.ts"))}
    import { make, awaitDeferred } from ${JSON.stringify(path.join(runtimeSrc, "deferred.ts"))}
    import { zeroDuration } from ${JSON.stringify(path.join(runtimeSrc, "clock.ts"))}
    const wait = () => flatMap(make(), awaitDeferred)
    const yieldLoop = () => flatMap(yieldNow(), yieldLoop)
    const body = ensuring(yieldLoop(), wait())
    const code = await runTestModules(
      [{ name: "basic", tests: timeout(zeroDuration(), test("loop", body)) }],
      { jobs: 1, timeoutMs: 0, cleanupGraceMs: 20, seed: "42" }
    )
    process.exitCode = code
  `
  const proc = Bun.spawn([process.execPath, "-e", script], {
    stdout: "pipe",
    stderr: "pipe",
  })
  const timer = setTimeout(() => proc.kill(), 5000)
  const [exitCode, stdout, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ])
  clearTimeout(timer)
  expect(exitCode).toBe(1)
  expect(stderr).toContain("basic::loop: resource leak after timeout\n")
  expect(stdout).toContain("FAIL basic::loop\n")
  expect(stdout).toContain("0 passed; 1 failed; 0 skipped\n")
})

test("runBenchmarkModules exits after flushing output when a yielding cleanup leaks", async () => {
  const script = `
    import { runBenchmarkModules } from ${JSON.stringify(path.join(runtimeSrc, "benchmark-host.ts"))}
    import { benchmark } from ${JSON.stringify(path.join(runtimeSrc, "benchmark.ts"))}
    import { ensuring, flatMap, yieldNow } from ${JSON.stringify(path.join(runtimeSrc, "effect.ts"))}
    import { make, awaitDeferred } from ${JSON.stringify(path.join(runtimeSrc, "deferred.ts"))}
    const wait = () => flatMap(make(), awaitDeferred)
    const yieldLoop = () => flatMap(yieldNow(), yieldLoop)
    const body = ensuring(yieldLoop(), wait())
    const code = await runBenchmarkModules(
      [{ name: "basic", benchmarks: benchmark("loop", body) }],
      {
        config: {
          warmup: 0,
          samples: 3,
          minimumSampleMs: 1,
          regressionThresholdPercent: 5,
          seed: "42",
          timeoutMs: 1,
          cleanupGraceMs: 20,
        },
        json: false,
        version: "0.0.0",
      }
    )
    process.exitCode = code
  `
  const proc = Bun.spawn([process.execPath, "-e", script], {
    stdout: "pipe",
    stderr: "pipe",
  })
  const timer = setTimeout(() => proc.kill(), 5000)
  const [exitCode, stdout, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ])
  clearTimeout(timer)
  expect(exitCode).toBe(1)
  expect(stderr).toBe("")
  expect(stdout).toContain("FAIL basic::loop: resource-leak:")
})

test("runTestModules flushes piped output larger than 64 KiB when a cleanup leaks", async () => {
  const script = `
    import { runTestModules, suite, test, timeout } from ${JSON.stringify(path.join(runtimeSrc, "test.ts"))}
    import { ensuring, flatMap, succeed, yieldNow } from ${JSON.stringify(path.join(runtimeSrc, "effect.ts"))}
    import { make, awaitDeferred } from ${JSON.stringify(path.join(runtimeSrc, "deferred.ts"))}
    import { zeroDuration } from ${JSON.stringify(path.join(runtimeSrc, "clock.ts"))}
    const wait = () => flatMap(make(), awaitDeferred)
    const yieldLoop = () => flatMap(yieldNow(), yieldLoop)
    const body = ensuring(yieldLoop(), wait())
    const passing = Array.from({ length: 5000 }, (_, i) => test(\`case-\${String(i).padStart(5, "0")}\`, succeed(undefined)))
    const code = await runTestModules(
      [
        { name: "bulk", tests: suite("many", passing) },
        { name: "basic", tests: timeout(zeroDuration(), test("loop", body)) },
      ],
      { jobs: 1, timeoutMs: 0, cleanupGraceMs: 20, seed: "42" }
    )
    process.exitCode = code
  `
  const proc = Bun.spawn(
    [
      "sh",
      "-c",
      '{ "$0" -e "$1"; echo "exit $?" >&2; } | (sleep 1; cat)',
      process.execPath,
      script,
    ],
    {
      stdout: "pipe",
      stderr: "pipe",
    }
  )
  const timer = setTimeout(() => proc.kill(), 10000)
  const [exitCode, stdout, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ])
  clearTimeout(timer)
  expect(exitCode).toBe(0)
  expect(stderr).toContain("exit 1\n")
  expect(stderr).toContain("basic::loop: resource leak after timeout\n")
  expect(stdout.length).toBeGreaterThan(65536)
  expect(stdout).toContain("PASS bulk::many::case-04999\n")
  expect(stdout).toContain("FAIL basic::loop\n")
  expect(stdout).toContain("5000 passed; 1 failed; 0 skipped\n")
})
