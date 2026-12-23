// Runs children whose input breaks, on the real provider of the host.
import { fromUint8Array } from "../src/bytes"
import {
  addArguments,
  type ChildInput,
  captureLimit,
  command,
  runCaptured,
  runStreaming,
  SearchPath,
  terminationGrace,
  WriteChildStdin,
} from "../src/child-process"
import { type Duration, milliseconds } from "../src/clock"
import {
  createEffectExecution,
  type EffectContext,
  fail,
  run,
} from "../src/effect"
import { createProviderChildProcesses } from "../src/provider-child-process"
import { ProviderPackageLoader } from "../src/provider-package"
import { empty, fromPull, runCollect } from "../src/stream"

const target = process.argv[2] as "bun-process" | "node-process"
const { provider: entry } = await (target === "bun-process"
  ? import("../../providers/bun/child-process")
  : import("../../providers/node/child-process"))
const provider = `seseragi/runtime-${target === "bun-process" ? "bun" : "node"}#child-process`
const loader = new ProviderPackageLoader(target, [
  {
    provider,
    service: "std/child-process::ChildProcesses",
    target,
    module: "probe",
    exportName: "provider",
    loadMode: "lazy",
    importModule: async () => ({ provider: entry }),
  },
])
const childProcesses = createProviderChildProcesses(await loader.load(provider))

async function collect(
  executable: string,
  arguments_: string[],
  next: (index: number, context: EffectContext) => Promise<ChildInput | null>
) {
  const base = command(SearchPath(executable))
  if (base.tag === "Left") throw new Error("invalid command")
  const configured = addArguments(arguments_, base.value)
  if (configured.tag === "Left") throw new Error("invalid arguments")
  let index = 0
  const input = fromPull(async () => ({
    async pull(context: EffectContext) {
      const value = await next(index++, context)
      return value === null
        ? { done: true as const, value: undefined }
        : { done: false as const, value }
    },
    close() {},
  }))
  const result = await run(
    runCollect(runStreaming(input as never, configured.value)),
    { childProcesses } as never
  )
  if (result.kind === "failure") return result
  return (result.value as { tag: string; value: unknown }[]).at(-1)
}

const write = (length: number) =>
  WriteChildStdin(fromUint8Array(new Uint8Array(length).fill(97)))
const pause = () => new Promise((resolve) => setTimeout(resolve, 50))

const failed: unknown[] = []
for (let round = 0; round < 10; round += 1) {
  failed.push(
    await collect("cat", [], async (index, context) =>
      index === 0
        ? write(1)
        : ((await fail("boom")(undefined, context)) as never)
    )
  )
}
// The child closes its input and stays alive.
const closed = await collect(
  "sh",
  ["-c", "exec 0<&-; exec sleep 5"],
  async () => {
    await pause()
    return write(200_000)
  }
)
// The child ends before its input does.
const ended = await collect("sh", ["-c", "exit 3"], async () => {
  await pause()
  return write(1)
})
// A process that the child started keeps the pipes open after the child ends.
const stopped: number[] = []
const grace = milliseconds(300)
if (grace.tag === "Left") throw new Error("invalid grace")
for (const script of ["sleep 8; true", "trap '' TERM; sleep 8; true"]) {
  const base = command(SearchPath("sh"))
  if (base.tag === "Left") throw new Error("invalid command")
  const configured = addArguments(["-c", script], base.value)
  if (configured.tag === "Left") throw new Error("invalid arguments")
  const short = terminationGrace(grace.value as Duration, configured.value)
  const limit = captureLimit(16)
  if (limit.tag === "Left") throw new Error("invalid limit")
  for (const effect of [
    runCollect(runStreaming(empty() as never, short)),
    runCaptured(limit.value, fromUint8Array(new Uint8Array()), short),
  ]) {
    const execution = createEffectExecution()
    const ended = Promise.resolve(
      (effect as never as (_: unknown, context: EffectContext) => unknown)(
        { childProcesses },
        execution.context
      )
    ).catch(() => undefined)
    await new Promise((resolve) => setTimeout(resolve, 200))
    const started = performance.now()
    await execution.cancel()
    await ended
    stopped.push(performance.now() - started)
  }
}
// The pipe breaks under a write before the host reports the exit.
const raced: unknown[] = []
for (const length of [16, 300_000]) {
  for (let round = 0; round < 10; round += 1) {
    raced.push(
      await collect("sh", ["-c", "exit 3"], async (index) => {
        if (index % 100 === 99) await pause()
        return write(length)
      })
    )
  }
}
await loader.shutdown()
console.log(JSON.stringify({ failed, closed, ended, raced, stopped }))
