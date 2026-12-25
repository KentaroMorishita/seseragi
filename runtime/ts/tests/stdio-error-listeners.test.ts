import { expect, test } from "bun:test"
import { stderr, stdout } from "node:process"
import { liveConsole } from "../src/console"
import { LogInfo, liveLogger } from "../src/logger"

async function withStreamWrite(
  stream: NodeJS.WriteStream,
  write: typeof stdout.write,
  check: () => Promise<void>
) {
  const original = stream.write
  const listeners = stream.listeners("error")
  stream.write = write
  try {
    await check()
    await new Promise<void>((resolve) => setImmediate(resolve))
    expect(stream.listeners("error")).toEqual(listeners)
  } finally {
    stream.write = original
  }
}

for (const emitError of [true, false]) {
  test(`stdout callback failures settle concurrent writes and release listeners (event=${emitError})`, async () => {
    const error = new Error("stdout write failed")
    const listeners = stdout.listenerCount("error")
    let calls = 0
    await withStreamWrite(
      stdout,
      (_text, callback) => {
        if (typeof callback !== "function") {
          throw new Error("expected a write callback")
        }
        calls++
        process.nextTick(() => {
          callback(error)
          if (emitError) stdout.emit("error", error)
        })
        return false
      },
      async () => {
        const writes = Array.from({ length: 32 }, () =>
          liveConsole.println("x")
        )
        expect(stdout.listenerCount("error")).toBe(listeners + 1)
        const results = await Promise.all(writes)
        expect(calls).toBe(32)
        for (const result of results) {
          expect(result).toEqual({
            kind: "failure",
            error: { kind: "console-error", message: "stdout write failed" },
          })
        }
      }
    )
  })
}

test("stdout synchronous Error and non-Error throws release listeners", async () => {
  await withStreamWrite(
    stdout,
    () => {
      throw new Error("sync stdout failure")
    },
    async () => {
      expect(await liveConsole.print("x")).toEqual({
        kind: "failure",
        error: { kind: "console-error", message: "sync stdout failure" },
      })
    }
  )

  const defect = Symbol("stdout defect")
  await withStreamWrite(
    stdout,
    () => {
      throw defect
    },
    async () => {
      await expect(liveConsole.print("x")).rejects.toBe(defect)
    }
  )
})

for (const emitError of [true, false]) {
  test(`logger stderr callback failures settle concurrent writes and release listeners (event=${emitError})`, async () => {
    const error = new Error("logger write failed")
    const listeners = stderr.listenerCount("error")
    let calls = 0
    await withStreamWrite(
      stderr,
      (_text, callback) => {
        if (typeof callback !== "function") {
          throw new Error("expected a write callback")
        }
        calls++
        process.nextTick(() => {
          callback(error)
          if (emitError) stderr.emit("error", error)
        })
        return false
      },
      async () => {
        const writes = Array.from({ length: 32 }, () =>
          liveLogger.log({
            level: LogInfo,
            message: "x",
            fields: { tag: "Nil" },
          })
        )
        expect(stderr.listenerCount("error")).toBe(listeners + 1)
        const results = await Promise.all(writes)
        expect(calls).toBe(32)
        for (const result of results) {
          expect(result).toEqual({
            kind: "failure",
            error: { kind: "log-error", message: "logger write failed" },
          })
        }
      }
    )
  })
}

test("logger stderr synchronous Error and non-Error throws release listeners", async () => {
  await withStreamWrite(
    stderr,
    () => {
      throw new Error("sync logger failure")
    },
    async () => {
      expect(
        await liveLogger.log({
          level: LogInfo,
          message: "x",
          fields: { tag: "Nil" },
        })
      ).toEqual({
        kind: "failure",
        error: { kind: "log-error", message: "sync logger failure" },
      })
    }
  )

  const defect = Symbol("logger defect")
  await withStreamWrite(
    stderr,
    () => {
      throw defect
    },
    async () => {
      await expect(
        liveLogger.log({
          level: LogInfo,
          message: "x",
          fields: { tag: "Nil" },
        })
      ).rejects.toBe(defect)
    }
  )
})
