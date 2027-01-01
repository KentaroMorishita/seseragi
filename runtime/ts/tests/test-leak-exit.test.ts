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
          // The deadline is also checked before the body starts.
          timeoutMs: 200,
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

test("long case and cleanup timers stay within the host limit and are cancelled", async () => {
  const script = `
    import { runTestModules, test, timeout } from ${JSON.stringify(path.join(runtimeSrc, "test.ts"))}
    import { flatMap, yieldNow, succeed } from ${JSON.stringify(path.join(runtimeSrc, "effect.ts"))}
    import { milliseconds } from ${JSON.stringify(path.join(runtimeSrc, "clock.ts"))}
    const limit = 2147483647
    const schedule = globalThis.setTimeout
    let chunks = 0
    globalThis.setTimeout = (fn, ms, ...args) => {
      if (ms > limit) throw new Error("oversized timer: " + ms)
      if (ms === limit) chunks++
      return schedule(fn, ms, ...args)
    }
    const spin = n => n === 0 ? succeed(undefined) : flatMap(yieldNow(), () => spin(n - 1))
    for (const ms of [limit, limit + 1]) {
      const basic = test("slow", spin(30))
      const override = timeout(milliseconds(ms).value, test("override", spin(30)))
      const code = await runTestModules(
        [{ name: "basic", tests: basic }, { name: "local", tests: override }],
        { jobs: 1, timeoutMs: ms, cleanupGraceMs: limit + 1, seed: "42" }
      )
      if (code !== 0) throw new Error("failed case")
    }
    if (chunks !== 8) throw new Error("expected eight long timers, got " + chunks)
  `
  const proc = Bun.spawn([process.execPath, "-e", script], {
    stdout: "pipe",
    stderr: "pipe",
    timeout: 4000,
  })
  const [code, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stderr).text(),
  ])
  expect(stderr).toBe("")
  expect(code).toBe(0)
})
