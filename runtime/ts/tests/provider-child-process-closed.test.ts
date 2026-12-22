import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderChildProcesses } from "../src/provider-child-process"

const makeChildProcesses = (failure: unknown) =>
  createProviderChildProcesses(
    {
      provider: "acme/child#cp",
      service: "std/child-process::ChildProcesses",
      entry: {
        runInherited: async () => ({ kind: "failure", failure }),
      },
    },
    () => "/tmp"
  )

describe("provider-child-process closed error and signal validation (#1977)", () => {
  test("accepts canonical child failure and rejects extra or inherited fields", async () => {
    const ctx = createEffectExecution().context
    const command = {
      executable: { tag: "search-path" as const, value: "echo" },
      arguments: [],
      directory: "",
      hasDirectory: false,
      clearEnvironment: false,
      environment: [],
      terminationGraceMilliseconds: 0,
      outputBufferChunks: 1,
    }
    const ok = await makeChildProcesses({
      tag: "ChildInputAfterClose",
    }).runInherited(command, ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeChildProcesses({
        tag: "ChildInputAfterClose",
        extra: true,
      }).runInherited(command, ctx)
    ).rejects.toThrow()

    await expect(
      makeChildProcesses({
        tag: "UnsupportedChildSignal",
        value: { tag: "Interrupt", extra: 1 },
      }).runInherited(command, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ tag: "ChildInputAfterClose" })
    await expect(
      makeChildProcesses(inherited).runInherited(command, ctx)
    ).rejects.toThrow()
  })
})
