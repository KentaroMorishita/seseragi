import { describe, expect, test } from "bun:test"
import { spawn } from "node:child_process"
import { EventEmitter } from "node:events"
import path from "node:path"
import manifest from "../package.json"

const {
  createProjectCommandController,
  killProcessTree,
  resolveProjectRoot,
  validateCliVersion,
} = require("../project-commands")

class MockStream extends EventEmitter {
  write(text: string) {
    this.emit("data", Buffer.from(text))
  }
}

class MockChild extends EventEmitter {
  stdout = new MockStream()
  stderr = new MockStream()
  killedWith: string | undefined

  kill(signal?: string) {
    this.killedWith = signal
    queueMicrotask(() => this.emit("close", 0, signal ?? null))
    return true
  }
}

/** With `answer`, a message stays open until the returned promise ends. */
function projectHarness(
  answer?: (message: string) => Promise<string | undefined>
) {
  const stops: { child: MockChild; force: boolean }[] = []
  const commands = new Map<string, (...args: unknown[]) => unknown>()
  const children: MockChild[] = []
  const spawns: Array<{
    command: string
    arguments: string[]
    options: { cwd: string }
  }> = []
  const lines: string[] = []
  const opened: string[] = []
  const information: string[] = []
  const errors: string[] = []
  const watchers: Array<{
    pattern: string
    change?: (uri: { fsPath: string }) => void
  }> = []
  let workspaceChange: (() => void) | undefined
  const status = { text: "", tooltip: "", command: "", show() {} }
  const output = {
    append(value: string) {
      lines.push(value)
    },
    appendLine(value: string) {
      lines.push(`${value}\n`)
    },
    show() {},
    dispose() {},
  }
  const workspace = path.resolve("/workspace")
  const project = path.join(workspace, "apps", "site")
  const source = path.join(project, "src/main.ssrg")
  const vscode = {
    StatusBarAlignment: { Left: 1 },
    Uri: {
      parse(value: string) {
        return { value }
      },
    },
    env: {
      async openExternal(uri: { value: string }) {
        opened.push(uri.value)
        return true
      },
    },
    workspace: {
      workspaceFolders: [{ uri: { fsPath: workspace } }],
      getConfiguration() {
        return {
          get(_key: string, fallback: string) {
            return "/tools/seseragi" || fallback
          },
        }
      },
      createFileSystemWatcher(pattern: string) {
        const watcher: {
          pattern: string
          change?: (uri: { fsPath: string }) => void
        } = { pattern }
        watchers.push(watcher)
        return {
          onDidChange(callback: (uri: { fsPath: string }) => void) {
            watcher.change = callback
          },
          onDidCreate() {},
          onDidDelete() {},
          dispose() {},
        }
      },
      onDidChangeWorkspaceFolders(callback: () => void) {
        workspaceChange = callback
        return { dispose() {} }
      },
    },
    window: {
      activeTextEditor: {
        document: { uri: { scheme: "file", fsPath: source } },
      },
      createOutputChannel() {
        return output
      },
      createStatusBarItem() {
        return status
      },
      async showInformationMessage(message: string) {
        information.push(message)
        return answer?.(message)
      },
      async showErrorMessage(message: string) {
        errors.push(message)
        return answer?.(message)
      },
    },
    commands: {
      registerCommand(
        command: string,
        callback: (...args: unknown[]) => unknown
      ) {
        commands.set(command, callback)
        return { dispose() {} }
      },
      async executeCommand() {},
    },
  }
  const controller = createProjectCommandController({
    vscode,
    processSpawner(
      command: string,
      arguments_: string[],
      options: { cwd: string }
    ) {
      const child = new MockChild()
      children.push(child)
      spawns.push({ command, arguments: arguments_, options })
      return child
    },
    versionReader: async () => ({
      name: "seseragi",
      version: manifest.version,
      target: "aarch64-apple-darwin",
    }),
    expectedTarget: "aarch64-apple-darwin",
    existsSync(candidate: string) {
      return candidate === path.join(project, "seseragi.toml")
    },
    platform: "darwin",
    rebuildTimeout: 10,
    killTree(child: MockChild, _platform: string, force: boolean) {
      stops.push({ child, force })
    },
  })
  const context = { subscriptions: [] as unknown[] }
  return {
    children,
    commands,
    context,
    controller,
    errors,
    information,
    lines,
    opened,
    output,
    project,
    source,
    spawns,
    status,
    stops,
    watchers,
    workspaceClosed() {
      vscode.workspace.workspaceFolders = []
      workspaceChange?.()
    },
  }
}

async function waitFor(condition: () => boolean) {
  for (let index = 0; index < 20; index += 1) {
    if (condition()) return
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
  throw new Error("timed out waiting for test condition")
}

describe("VS Code project command integration", () => {
  test("validates CLI identity, version, and target", () => {
    const version = {
      name: "seseragi",
      version: manifest.version,
      target: "aarch64-apple-darwin",
    }
    expect(validateCliVersion(version, "aarch64-apple-darwin")).toEqual(version)
    expect(() =>
      validateCliVersion({ ...version, name: "seseragi-lsp" })
    ).toThrow("not the Seseragi CLI")
    expect(() => validateCliVersion({ ...version, version: "0.3.0" })).toThrow(
      "extension/CLI version mismatch"
    )
    expect(() => validateCliVersion(version, "x86_64-apple-darwin")).toThrow(
      "extension/CLI target mismatch"
    )
  })

  test("resolves the nearest manifest inside the owning workspace", () => {
    const workspace = path.resolve("/workspace")
    const project = path.join(workspace, "apps", "site")
    expect(
      resolveProjectRoot({
        resourcePath: path.join(project, "src", "main.ssrg"),
        workspaceFolders: [{ uri: { fsPath: workspace } }],
        existsSync(candidate: string) {
          return candidate === path.join(project, "seseragi.toml")
        },
      })
    ).toBe(project)
    expect(() =>
      resolveProjectRoot({
        resourcePath: path.resolve("/outside/main.ssrg"),
        workspaceFolders: [{ uri: { fsPath: workspace } }],
      })
    ).toThrow("outside the open workspace")
  })

  test("accepts a child directory beginning with two dots and rejects a sibling", () => {
    const workspace = path.resolve("/workspace")
    const project = path.join(workspace, "..cache", "project")
    const resolve = (resourcePath: string) =>
      resolveProjectRoot({
        resourcePath,
        workspaceFolders: [{ uri: { fsPath: workspace } }],
        existsSync: (candidate: string) =>
          candidate === path.join(project, "seseragi.toml"),
      })
    expect(resolve(path.join(project, "src", "main.ssrg"))).toBe(project)
    expect(() => resolve(path.resolve("/workspace-other/main.ssrg"))).toThrow(
      "outside the open workspace"
    )
  })

  test("registers commands and runs canonical CLI processes without terminals", async () => {
    const harness = projectHarness()
    await harness.controller.activate(harness.context)
    expect([...harness.commands.keys()]).toEqual([
      "seseragi.showProjectOutput",
      "seseragi.runProject",
      "seseragi.buildWebApp",
      "seseragi.startDevelopmentServer",
      "seseragi.stopDevelopmentServer",
      "seseragi.openInBrowser",
    ])

    const run = harness.commands.get("seseragi.runProject")?.()
    await waitFor(() => harness.spawns.length === 1)
    expect(harness.spawns[0]).toEqual({
      command: "/tools/seseragi",
      arguments: ["run", harness.project],
      options: expect.objectContaining({ cwd: harness.project }),
    })
    harness.children[0].stdout.write("program output\n")
    harness.children[0].emit("close", 0, null)
    await run

    const build = harness.commands.get("seseragi.buildWebApp")?.()
    await waitFor(() => harness.spawns.length === 2)
    expect(harness.spawns[1].arguments).toEqual([
      "build",
      harness.project,
      "--target",
      "web",
      "--out-dir",
      "dist",
    ])
    harness.children[1].emit("close", 0, null)
    await build
    expect(harness.lines.join("")).toContain("program output")
  })

  test("owns one dev process, exposes its URL, rebuild state, and cleanup", async () => {
    const harness = projectHarness()
    await harness.controller.activate(harness.context)
    await harness.commands.get("seseragi.startDevelopmentServer")?.()
    const child = harness.children[0]
    expect(harness.spawns[0].arguments).toEqual(["dev", harness.project])
    child.stdout.write("Built web app (100 ms; reload 1)\n")
    child.stdout.write("Dev server: http://127.0.0.1:3000/\n")
    expect(harness.status.text).toContain("Seseragi Dev")
    expect(harness.status.tooltip).toContain("http://127.0.0.1:3000/")

    harness.watchers[0].change?.({ fsPath: harness.source })
    expect(harness.status.tooltip).toContain("rebuilding")
    child.stdout.write("Built web app (90 ms; reload 2)\n")
    expect(harness.status.tooltip).toContain("http://127.0.0.1:3000/")
    child.stderr.write("error[SES-N0001]\nBuild failed\n")
    expect(harness.status.tooltip).toContain("compiler diagnostics")
    child.stdout.write("Built web app (80 ms; reload 3)\n")
    expect(harness.status.tooltip).toContain("http://127.0.0.1:3000/")

    await harness.commands.get("seseragi.openInBrowser")?.()
    expect(harness.opened).toEqual(["http://127.0.0.1:3000/"])
    await harness.commands.get("seseragi.startDevelopmentServer")?.()
    expect(harness.children).toHaveLength(1)
    expect(harness.information.join("\n")).toContain("already running")

    harness.workspaceClosed()
    expect(child.killedWith).toBe("SIGINT")
    await harness.controller.deactivate()
    expect(harness.children).toHaveLength(1)
  })

  const open = () => new Promise<undefined>(() => {})

  test("starts the next command while an error message is open", async () => {
    const harness = projectHarness(open)
    await harness.controller.activate(harness.context)
    await harness.commands.get("seseragi.runProject")?.()
    harness.children[0].emit("close", 1, null)
    await waitFor(() => harness.errors.length === 1)
    await harness.commands.get("seseragi.runProject")?.()
    expect(harness.children).toHaveLength(2)

    await harness.commands.get("seseragi.startDevelopmentServer")?.()
    await harness.commands.get("seseragi.startDevelopmentServer")?.()
    harness.children[1].emit("close", 0, null)
    await harness.commands.get("seseragi.buildWebApp")?.()
    expect(harness.spawns.map((spawned) => spawned.arguments[0])).toEqual([
      "run",
      "run",
      "dev",
      "build",
    ])
  })

  test("a program that keeps running can be stopped", async () => {
    let answer: string | undefined
    const harness = projectHarness(async () => answer)
    await harness.controller.activate(harness.context)
    await harness.commands.get("seseragi.runProject")?.()
    await harness.commands.get("seseragi.runProject")?.()
    expect(harness.information.join("\n")).toContain("run is still running")
    expect([harness.children.length, harness.stops.length]).toEqual([1, 0])

    answer = "Stop"
    await harness.commands.get("seseragi.runProject")?.()
    await waitFor(() => harness.stops.length === 1)
    expect(harness.stops[0].force).toBe(false)
    harness.children[0].emit("close", 130, null)
    expect(harness.errors).toEqual([])
    await harness.commands.get("seseragi.runProject")?.()
    expect(harness.children).toHaveLength(2)

    harness.workspaceClosed()
    expect(harness.stops).toHaveLength(2)
    const deactivated = harness.controller.deactivate()
    harness.children[1].emit("close", 130, null)
    await deactivated
    expect(harness.stops.every(({ force }) => !force)).toBe(true)
  })

  test("a failed run leaves the state of the development server", async () => {
    const harness = projectHarness()
    await harness.controller.activate(harness.context)
    await harness.commands.get("seseragi.startDevelopmentServer")?.()
    harness.children[0].stdout.write("Dev server: http://127.0.0.1:3000/\n")
    await harness.commands.get("seseragi.runProject")?.()
    harness.children[1].emit("close", 1, null)
    await waitFor(() => harness.errors.length === 1)
    expect(harness.status.tooltip).toContain("running")

    // `seseragi dev` prints nothing for a save that changes nothing.
    harness.watchers[0].change?.({ fsPath: harness.source })
    harness.watchers[0].change?.({ fsPath: harness.source })
    expect(harness.status.tooltip).toContain("rebuilding")
    await new Promise((resolve) => setTimeout(resolve, 30))
    expect(harness.status.tooltip).toContain("http://127.0.0.1:3000/")
  })

  test("output keeps a character that two chunks share", async () => {
    const harness = projectHarness()
    await harness.controller.activate(harness.context)
    await harness.commands.get("seseragi.runProject")?.()
    const bytes = Buffer.from("こんにちは")
    harness.children[0].stdout.emit("data", bytes.subarray(0, 4))
    harness.children[0].stdout.emit("data", bytes.subarray(4))
    expect(harness.lines.join("")).toContain("こんにちは")
  })

  test.skipIf(process.platform === "win32")(
    "stops a command together with the program it started",
    async () => {
      // Like `seseragi run`, the outer process leaves SIGINT to its program.
      const inner = "console.log('ready'); setInterval(() => {}, 1000)"
      const outer = `process.on("SIGINT", () => {}); const c = require("node:child_process").spawn(process.execPath, ["-e", ${JSON.stringify(inner)}], { stdio: "inherit" }); c.on("close", () => process.exit(130))`
      const child = spawn(process.execPath, ["-e", outer], {
        detached: true,
        stdio: ["ignore", "pipe", "inherit"],
      })
      const closed = new Promise((resolve) => child.once("close", resolve))
      await new Promise((resolve) => child.stdout.once("data", resolve))
      killProcessTree(child, process.platform, false)
      expect(await closed).toBe(130)
    }
  )
})
