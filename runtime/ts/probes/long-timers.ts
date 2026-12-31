// Gives every limit a longer delay than one host timer can take.
import { existsSync } from "node:fs"
import { fromUint8Array } from "../src/bytes"
import {
  addArguments,
  captureLimit,
  command,
  runCaptured,
  SearchPath,
  terminationGrace,
} from "../src/child-process"
import { type Duration, milliseconds } from "../src/clock"
import { createEffectExecution, type EffectContext } from "../src/effect"
import { installProcessShutdown } from "../src/process"
import { createProviderChildProcesses } from "../src/provider-child-process"
import { ProviderPackageLoader } from "../src/provider-package"

const long = 2_147_483_648
const [target, marker] = process.argv.slice(2) as [
  "bun-process" | "node-process",
  string,
]
const pause = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))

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
const right = <A>(result: { tag: string; value: unknown }): A => {
  if (result.tag !== "Right") throw new Error("invalid value")
  return result.value as A
}
const script = `trap 'sleep 0.3; echo done > "${marker}"; exit' TERM; echo > "${marker}.ready"; while :; do sleep 0.05; done`
const child = terminationGrace(
  right<Duration>(milliseconds(long)),
  right(addArguments(["-c", script], right(command(SearchPath("sh")))))
)
const execution = createEffectExecution()
const effect = runCaptured(
  right(captureLimit(16)),
  fromUint8Array(new Uint8Array()),
  child
) as never as (_: unknown, context: EffectContext) => unknown
const ended = Promise.resolve(
  effect({ childProcesses }, execution.context)
).catch(() => undefined)
while (!existsSync(`${marker}.ready`)) await pause(10)
await execution.cancel()
await ended
const childCleaned = existsSync(marker)

let stopped = false
const shutdown = installProcessShutdown(
  {
    cancel: async () => {
      await pause(200)
      stopped = true
    },
  } as never,
  { mode: "cancel", graceMs: long }
)
process.kill(process.pid, "SIGINT")
while (!stopped) await pause(10)
await shutdown.close()
console.log(
  JSON.stringify({
    childCleaned,
    stopped,
  })
)
