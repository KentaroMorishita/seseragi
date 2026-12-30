import { expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

test("Bun and Node keep a connection only for a request that may use it", async () => {
  const directory = mkdtempSync(join(tmpdir(), "seseragi-http-pool-"))
  try {
    const probe = resolve(import.meta.dir, "http-connection-pool.probe.ts")
    const built = await Bun.build({
      entrypoints: [probe],
      outdir: directory,
      target: "node",
    })
    expect(built.success).toBe(true)
    await Promise.all(
      [
        ["node", join(directory, "http-connection-pool.probe.js")],
        [process.execPath, probe],
      ].map(async ([command, script]) => {
        const child = Bun.spawn([command!, script!], {
          stdout: "pipe",
          stderr: "pipe",
          timeout: 15_000,
        })
        const started = performance.now()
        const [stdout, stderr, exitCode] = await Promise.all([
          new Response(child.stdout).text(),
          new Response(child.stderr).text(),
          child.exited,
        ])
        expect({ command, exitCode, stderr }).toEqual({
          command,
          exitCode: 0,
          stderr: "",
        })
        // Each digit is the number of the connection that served a request.
        expect(JSON.parse(stdout)).toEqual({
          shared: "001123",
          closed: "012",
          reset: "012",
          stray: "012",
          refused: "012",
          "no time": "012",
          "sent again": ["hello", "hello"],
          "begun answer": "HttpProtocolFailure after 2",
          cancelled: [true, "hello"],
          "time is up": true,
        })
        // The scenarios pause for 2.4 seconds. A waiting connection would
        // hold back the end for 4 more.
        expect(performance.now() - started).toBeLessThan(5_500)
      })
    )
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}, 20_000)
