import { describe, expect, test } from "bun:test"
import type { ProviderCommand } from "../src/child-process"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import { createProviderChildProcesses } from "../src/provider-child-process"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"

let nextProviderId = 0

function validCommand(
  overrides: Partial<ProviderCommand> = {}
): ProviderCommand {
  return {
    executable: { tag: "search-path", value: "echo" },
    arguments: ["hi"],
    directory: "",
    hasDirectory: false,
    clearEnvironment: false,
    environment: [],
    terminationGraceMilliseconds: 100,
    outputBufferChunks: 4,
    ...overrides,
  }
}

async function runInherited(command: ProviderCommand) {
  const provider = `test/child-process-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/child-process::ChildProcesses",
    targets: ["bun-process"],
    operations: {
      async runInherited(input) {
        const { executable } = input as ProviderCommand
        if (executable.value.includes("\0")) {
          return {
            kind: "failure",
            failure: {
              tag: "ChildSpawnFailed",
              value: {
                executable: { tag: "SearchPath", value: executable.value },
                detail: "invalid executable",
              },
            },
          }
        }
        return { kind: "success", value: { tag: "ChildExited", value: 0 } }
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/child-process::ChildProcesses",
      target: "bun-process",
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  const cp = createProviderChildProcesses(loaded)
  const execution = createEffectExecution()
  try {
    return await cp.runInherited(command, execution.context)
  } finally {
    await execution.close()
  }
}

describe("provider-child-process validateCommand", () => {
  test("rejects invalid executable, args, directory, and environment strings", async () => {
    for (const bad of [
      validCommand({ executable: { tag: "search-path", value: "" } }),
      validCommand({ executable: { tag: "search-path", value: "bin/echo" } }),
      validCommand({ executable: { tag: "search-path", value: "bin\\echo" } }),
      validCommand({ executable: { tag: "path", value: "" } }),
      validCommand({ executable: { tag: "path", value: "/bin/ec\0ho" } }),
      validCommand({ arguments: ["ok", "bad\0arg"] }),
      validCommand({ hasDirectory: true, directory: "" }),
      validCommand({ hasDirectory: true, directory: "/tmp/a\0b" }),
      validCommand({
        environment: [{ name: "A\0B", value: "1", unset: false }],
      }),
      validCommand({
        environment: [{ name: "A", value: "1\u00002", unset: false }],
      }),
    ]) {
      await expect(runInherited(bad)).rejects.toThrow(/command is invalid/)
    }
  })

  test("returns the adapter failure for a search-path executable with NUL", async () => {
    const result = await runInherited(
      validCommand({ executable: { tag: "search-path", value: "ec\0ho" } })
    )
    expect(result).toMatchObject({
      kind: "failure",
      error: { tag: "ChildSpawnFailed" },
    })
  })

  test("leaves empty and '=' environment names to the adapter", async () => {
    for (const name of ["", "A=B"]) {
      const result = await runInherited(
        validCommand({ environment: [{ name, value: "1", unset: false }] })
      )
      expect(result.kind).toBe("success")
    }
  })

  test("accepts valid command", async () => {
    const result = await runInherited(
      validCommand({
        executable: { tag: "path", value: "/bin/echo" },
        hasDirectory: true,
        directory: "/tmp",
        environment: [{ name: "FOO", value: "bar", unset: false }],
      })
    )
    expect(result.kind).toBe("success")
  })
})
