import { expect, jest, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { maximumTimerMilliseconds, startTimer } from "../src/long-timer"

test("a long timer waits for all of its delay", () => {
  const schedule = globalThis.setTimeout
  const steps: number[] = []
  const pending: (() => void)[] = []
  globalThis.setTimeout = ((action: () => void, delay: number) => {
    steps.push(delay)
    pending.push(action)
  }) as never
  try {
    const action = jest.fn()
    startTimer(2 * maximumTimerMilliseconds + 5, action)
    for (let step = 0; step < 3; step += 1) {
      expect(action).not.toHaveBeenCalled()
      pending.shift()!()
    }
    expect(action).toHaveBeenCalledTimes(1)
    expect(steps).toEqual([
      maximumTimerMilliseconds,
      maximumTimerMilliseconds,
      5,
    ])
  } finally {
    globalThis.setTimeout = schedule
  }
})

test.skipIf(process.platform === "win32")(
  "limits longer than a host timer do not end the work early",
  async () => {
    const directory = mkdtempSync(join(tmpdir(), "seseragi-long-timers-"))
    try {
      const build = await Bun.build({
        entrypoints: [join(import.meta.dir, "../probes/long-timers.ts")],
        outdir: directory,
        target: "node",
      })
      expect(build.success).toBe(true)
      const runs = [
        ["node", "node-process"],
        [process.execPath, "bun-process"],
      ].map(async ([command, target]) => {
        const child = Bun.spawn(
          [
            command!,
            join(directory, "long-timers.js"),
            target!,
            join(directory, target!),
          ],
          { stdout: "pipe", stderr: "pipe", timeout: 20_000 }
        )
        const [stdout, stderr] = await Promise.all([
          new Response(child.stdout).text(),
          new Response(child.stderr).text(),
          child.exited,
        ])
        expect({ target, stdout, stderr }).toEqual({
          target,
          stdout: `${JSON.stringify({
            childCleaned: true,
            stopped: true,
          })}\n`,
          stderr: "",
        })
      })
      await Promise.all(runs)
    } finally {
      rmSync(directory, { recursive: true, force: true })
    }
  },
  30_000
)
