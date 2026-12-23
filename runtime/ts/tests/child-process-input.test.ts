import { expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

test.skipIf(process.platform === "win32")(
  "a child whose input breaks ends the run without an unhandled error",
  async () => {
    const directory = mkdtempSync(join(tmpdir(), "seseragi-child-input-"))
    try {
      const build = await Bun.build({
        entrypoints: [
          join(import.meta.dir, "../probes/child-process-input.ts"),
        ],
        outdir: directory,
        target: "node",
      })
      expect(build.success).toBe(true)
      const runs = [
        ["node", "node-process"],
        [process.execPath, "bun-process"],
      ].map(async ([command, target]) => {
        const child = Bun.spawn(
          [command!, join(directory, "child-process-input.js"), target!],
          { stdout: "pipe", stderr: "pipe", timeout: 20_000 }
        )
        const [stdout, stderr, exitCode] = await Promise.all([
          new Response(child.stdout).text(),
          new Response(child.stderr).text(),
          child.exited,
        ])
        return { exitCode, stderr, stdout }
      })
      for (const { exitCode, stderr, stdout } of await Promise.all(runs)) {
        expect({ exitCode, stderr }).toEqual({ exitCode: 0, stderr: "" })
        const { failed, closed, ended, raced, stopped, unread, events } =
          JSON.parse(stdout)
        expect(failed).toEqual(
          Array(10).fill({
            kind: "failure",
            error: { tag: "Left", value: "boom" },
          })
        )
        expect(closed).toMatchObject({
          kind: "failure",
          error: { tag: "Right", value: { tag: "ChildInputFailed" } },
        })
        const exit = {
          tag: "ChildExitedWith",
          value: { tag: "ChildExited", value: 3 },
        }
        expect(ended).toEqual(exit)
        expect(raced).toEqual(Array(20).fill(exit))
        expect(unread).toEqual(Array(25).fill(exit.value))
        expect(events).toEqual(["ChildStdoutChunk", "ChildExitedWith"])
        // The first two stop at once, the last two after the 300 ms grace.
        expect(stopped).toHaveLength(4)
        for (const elapsed of stopped) expect(elapsed).toBeLessThan(4_000)
        for (const elapsed of stopped.slice(2)) {
          expect(elapsed).toBeGreaterThan(250)
        }
      }
    } finally {
      rmSync(directory, { force: true, recursive: true })
    }
  },
  30_000
)
