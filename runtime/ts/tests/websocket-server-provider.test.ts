import { expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { ServerConnectionToken } from "../../providers/websocket-server-common"

test("WebSocket server isolates malformed input and handler failures in real Node and Bun processes", async () => {
  const directory = mkdtempSync(join(tmpdir(), "seseragi-websocket-isolation-"))
  try {
    const probe = resolve(
      import.meta.dir,
      "../probes/websocket-server-provider.ts"
    )
    const built = await Bun.build({
      entrypoints: [probe],
      outdir: directory,
      target: "node",
    })
    expect(built.success).toBe(true)
    for (const [command, script, target, scenario] of [
      ["node", join(directory, "websocket-server-provider.js"), "node", "all"],
      [process.execPath, probe, "bun", "all"],
      [process.execPath, probe, "bun", "drain"],
      [process.execPath, probe, "bun", "idle"],
    ]) {
      const child = Bun.spawn([command!, script!, target!, scenario!], {
        stdout: "pipe",
        stderr: "pipe",
      })
      const stdout = new Response(child.stdout).text()
      const stderr = new Response(child.stderr).text()
      let timeout: ReturnType<typeof setTimeout> | undefined
      try {
        const exited = await Promise.race([
          child.exited,
          new Promise<never>((_resolve, reject) => {
            timeout = setTimeout(
              () => reject(new Error("WebSocket probe timed out")),
              25_000
            )
          }),
        ])
        expect({ target, exited, stderr: await stderr }).toEqual({
          target,
          exited: 0,
          stderr: "",
        })
        expect(await stdout).toContain(
          `WebSocket server isolation probe passed: ${target}`
        )
      } finally {
        if (timeout !== undefined) clearTimeout(timeout)
        if (child.exitCode === null) {
          child.kill("SIGTERM")
          const killed = await Promise.race([
            child.exited.then(() => true),
            Bun.sleep(500).then(() => false),
          ])
          if (!killed) child.kill("SIGKILL")
          await child.exited
        }
        expect(() => process.kill(child.pid, 0)).toThrow()
      }
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}, 60_000)

test("a failed connection ends the sends whose writes are still open", async () => {
  const connection = new ServerConnectionToken(
    {
      protocol: "",
      // The peer reads nothing.
      write: () => new Promise<void>(() => undefined),
      close: () => undefined,
    },
    4
  )
  const sends = ["first", "second"].map((text) =>
    connection.send({ tag: "TextMessage", text })
  )
  connection.fail()
  for (const outcome of await Promise.all(sends)) {
    expect(outcome.kind).toBe("failure")
  }
})

test("a close takes no place in the full queue of a server connection", () => {
  const closes: unknown[] = []
  const connection = new ServerConnectionToken(
    {
      protocol: "",
      write: async () => undefined,
      close: (...input) => closes.push(input),
    },
    1
  )
  connection.emit({ tag: "TextMessage", text: "a" })
  connection.emit({
    tag: "RemoteClosed",
    close: { code: 1000, reason: "bye", wasClean: true },
  })
  const events: unknown[] = []
  connection.subscribe({
    next: (event) => events.push(event),
    complete: () => events.push("complete"),
    failure: (cause) => events.push(cause),
    defect: (cause) => events.push(cause),
  })
  expect(events).toEqual([
    { tag: "TextMessage", text: "a" },
    {
      tag: "RemoteClosed",
      close: { code: 1000, reason: "bye", wasClean: true },
    },
    "complete",
  ])
  expect(closes).toEqual([])
})

test("a cancelled send closes the connection and drops the waiting sends", async () => {
  const closes: unknown[] = []
  let writes = 0
  const connection = new ServerConnectionToken(
    {
      protocol: "",
      write() {
        writes += 1
        // The peer reads nothing.
        return new Promise<void>(() => undefined)
      },
      close: (...input) => closes.push(input),
    },
    4
  )
  const first = connection.send({ tag: "TextMessage", text: "first" })
  const second = connection.send({ tag: "TextMessage", text: "second" })
  await Promise.resolve()
  const cancel = (first as unknown as Record<symbol, () => void>)[
    Symbol.for("seseragi.provider-operation.cancellation.v1")
  ]!
  cancel()
  cancel()
  await first
  // The second send was not cancelled, but its connection closed.
  expect(await second).toEqual({
    kind: "failure",
    failure: {
      tag: "WebSocketClosed",
      message: "WebSocket closed while sending",
    },
  })
  expect(writes).toBe(1)
  expect(closes).toEqual([[1000, "cancelled"]])
  expect(await connection.send({ tag: "TextMessage", text: "late" })).toEqual({
    kind: "failure",
    failure: { tag: "WebSocketClosed", message: "WebSocket is closed" },
  })
})

test("a failed WebSocket releases pending send slots and drops queued sends", async () => {
  let rejectWrite = (_cause: Error): void => undefined
  let writes = 0
  const write = new Promise<void>((_resolve, reject) => {
    rejectWrite = reject
  })
  const connection = new ServerConnectionToken(
    {
      protocol: "",
      write() {
        writes += 1
        return write
      },
      close() {},
    },
    4
  )
  const sends = Array.from({ length: 16 }, () =>
    connection.send({
      tag: "TextMessage",
      text: "small",
    })
  )
  await Promise.resolve()
  expect(writes).toBe(1)
  expect(
    await connection.send({ tag: "TextMessage", text: "full" })
  ).toMatchObject({
    kind: "failure",
    failure: {
      tag: "WebSocketSendFailed",
      message: expect.stringContaining("backpressure"),
    },
  })
  connection.fail()
  rejectWrite(new Error("fixture closed transport"))
  const outcomes = await Promise.all(sends)
  expect(outcomes.every((outcome) => outcome.kind === "failure")).toBe(true)
  expect(writes).toBe(1)
  expect(await connection.send({ tag: "TextMessage", text: "closed" })).toEqual(
    {
      kind: "failure",
      failure: { tag: "WebSocketClosed", message: "WebSocket is closed" },
    }
  )
})
