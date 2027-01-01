import { statSync, writeSync } from "node:fs"
import nodeProcess from "node:process"
import {
  type Effect,
  type EffectContext,
  type EffectExecution,
  fail,
  type Unit,
} from "./effect"
import { type List, toArray } from "./list"
import { startTimer } from "./long-timer"
import { type Path, pathFromProvider } from "./path"
import { serviceFailure, serviceRead, serviceSuccess } from "./service"
import { fromPull, type Stream } from "./stream"
import { Just, type Maybe, Nothing } from "./sum"

const processBrand: unique symbol = Symbol("seseragi.process")

export type Process = Readonly<{ readonly [processBrand]: true }>
export type ProcessEnvironment = Readonly<{ readonly process: Process }>

const liveProcessValue = Object.freeze({ [processBrand]: true }) as Process
export const liveProcess: Process = liveProcessValue

export type Interrupt = Readonly<{ readonly tag: "Interrupt" }>
export type Terminate = Readonly<{ readonly tag: "Terminate" }>
export type Hangup = Readonly<{ readonly tag: "Hangup" }>
export type Quit = Readonly<{ readonly tag: "Quit" }>
export type User1 = Readonly<{ readonly tag: "User1" }>
export type User2 = Readonly<{ readonly tag: "User2" }>

export type ProcessSignal =
  | Interrupt
  | Terminate
  | Hangup
  | Quit
  | User1
  | User2

export const Interrupt: Interrupt = /* @__PURE__ */ Object.freeze({
  tag: "Interrupt",
})
export const Terminate: Terminate = /* @__PURE__ */ Object.freeze({
  tag: "Terminate",
})
export const Hangup: Hangup = /* @__PURE__ */ Object.freeze({ tag: "Hangup" })
export const Quit: Quit = /* @__PURE__ */ Object.freeze({ tag: "Quit" })
export const User1: User1 = /* @__PURE__ */ Object.freeze({ tag: "User1" })
export const User2: User2 = /* @__PURE__ */ Object.freeze({ tag: "User2" })

export type UnsupportedProcessSignal = Readonly<{
  readonly tag: "UnsupportedProcessSignal"
  readonly value: ProcessSignal
}>
export type ReservedProcessSignal = Readonly<{
  readonly tag: "ReservedProcessSignal"
  readonly value: ProcessSignal
}>
export type InvalidArgumentEncoding = Readonly<{
  readonly tag: "InvalidArgumentEncoding"
  readonly value: number
}>
export type InvalidEnvironmentName = Readonly<{
  readonly tag: "InvalidEnvironmentName"
  readonly value: string
}>
export type InvalidEnvironmentEncoding = Readonly<{
  readonly tag: "InvalidEnvironmentEncoding"
  readonly value: string
}>
export type CurrentDirectoryUnavailable = Readonly<{
  readonly tag: "CurrentDirectoryUnavailable"
}>

export type ProcessError =
  | UnsupportedProcessSignal
  | ReservedProcessSignal
  | InvalidArgumentEncoding
  | InvalidEnvironmentName
  | InvalidEnvironmentEncoding
  | CurrentDirectoryUnavailable

export function UnsupportedProcessSignal(
  value: ProcessSignal
): UnsupportedProcessSignal {
  return Object.freeze({ tag: "UnsupportedProcessSignal", value })
}

export function ReservedProcessSignal(
  value: ProcessSignal
): ReservedProcessSignal {
  return Object.freeze({ tag: "ReservedProcessSignal", value })
}

export function InvalidArgumentEncoding(
  value: number
): InvalidArgumentEncoding {
  return Object.freeze({ tag: "InvalidArgumentEncoding", value })
}

export function InvalidEnvironmentName(value: string): InvalidEnvironmentName {
  return Object.freeze({ tag: "InvalidEnvironmentName", value })
}

export function InvalidEnvironmentEncoding(
  value: string
): InvalidEnvironmentEncoding {
  return Object.freeze({ tag: "InvalidEnvironmentEncoding", value })
}

export const CurrentDirectoryUnavailable: CurrentDirectoryUnavailable =
  /* @__PURE__ */ Object.freeze({ tag: "CurrentDirectoryUnavailable" })

export function processArguments(
  _unit?: Unit
): Effect<ProcessEnvironment, ProcessError, ReadonlyArray<string>> {
  return serviceRead(async () => {
    const values = nodeProcess.argv.slice(2)
    if (values.some((value) => typeof value !== "string")) {
      return serviceFailure(InvalidArgumentEncoding(0))
    }
    return serviceSuccess(values)
  })
}

export function processEnvironment(
  name: string
): Effect<ProcessEnvironment, ProcessError, Maybe<string>> {
  return serviceRead(async () => {
    if (name.length === 0 || name.includes("\0")) {
      return serviceFailure(InvalidEnvironmentName(name))
    }
    const value = nodeProcess.env[name]
    return serviceSuccess(value === undefined ? Nothing : Just(value))
  })
}

export function currentDirectory(
  _unit?: Unit
): Effect<ProcessEnvironment, ProcessError, Path> {
  return serviceRead(async () => {
    try {
      const directory = nodeProcess.cwd()
      // The host decodes a name that is not UTF-8 with replacement characters.
      // The result names no directory, or another one.
      if (directory.includes("\uFFFD")) {
        const here = statSync(".", { bigint: true })
        const found = statSync(directory, { bigint: true })
        if (here.dev !== found.dev || here.ino !== found.ino) {
          return serviceFailure(CurrentDirectoryUnavailable)
        }
      }
      // Only Windows separates segments with a backslash. Elsewhere it belongs
      // to a name, and no Path can name such a directory.
      return serviceSuccess(
        pathFromProvider(
          nodeProcess.platform === "win32"
            ? directory.replaceAll("\\", "/")
            : directory
        )
      )
    } catch {
      return serviceFailure(CurrentDirectoryUnavailable)
    }
  })
}

type NodeSignal =
  | "SIGINT"
  | "SIGTERM"
  | "SIGHUP"
  | "SIGQUIT"
  | "SIGUSR1"
  | "SIGUSR2"

let cancelShutdownInstallations = 0

const signalNames: Readonly<Record<ProcessSignal["tag"], NodeSignal>> = {
  Interrupt: "SIGINT",
  Terminate: "SIGTERM",
  Hangup: "SIGHUP",
  Quit: "SIGQUIT",
  User1: "SIGUSR1",
  User2: "SIGUSR2",
}

function signalForTag(tag: ProcessSignal["tag"]): ProcessSignal {
  switch (tag) {
    case "Interrupt":
      return Interrupt
    case "Terminate":
      return Terminate
    case "Hangup":
      return Hangup
    case "Quit":
      return Quit
    case "User1":
      return User1
    case "User2":
      return User2
  }
}

/**
 * Passes on a termination signal, and drops an equal one that comes together
 * with it. A terminal sends Ctrl-C to the program and to the command that runs
 * it, and that command passes it on. The two are one request.
 */
export function onceTogether(handler: () => void): () => void {
  const togetherMs = 500
  let last: number | undefined
  return () => {
    const now = performance.now()
    if (last !== undefined && now - last < togetherMs) return
    last = now
    handler()
  }
}

function supportsSignal(signal: ProcessSignal): boolean {
  return (
    nodeProcess.platform !== "win32" ||
    signal.tag === "Interrupt" ||
    signal.tag === "Terminate"
  )
}

export function signals(
  watched: Readonly<{
    readonly tag: "NonEmpty"
    readonly head: ProcessSignal
    readonly tail: List<ProcessSignal>
  }>
): Stream<ProcessEnvironment, ProcessError, ProcessSignal> {
  const requested = [watched.head, ...toArray(watched.tail)]
  const unique = requested.filter(
    (signal, index) =>
      requested.findIndex((candidate) => candidate.tag === signal.tag) === index
  )
  return fromPull<ProcessEnvironment, ProcessError, ProcessSignal>(
    async (_environment, context) => {
      const unsupported = unique.find((signal) => !supportsSignal(signal))
      if (unsupported !== undefined) {
        return await fail(UnsupportedProcessSignal(unsupported))(
          _environment,
          context
        )
      }
      if (cancelShutdownInstallations > 0) {
        const reserved = unique.find(
          (signal) => signal.tag === "Interrupt" || signal.tag === "Terminate"
        )
        if (reserved !== undefined) {
          return await fail(ReservedProcessSignal(reserved))(
            _environment,
            context
          )
        }
      }
      const queue: ProcessSignal[] = []
      let pending:
        | Readonly<{
            readonly resolve: (result: IteratorResult<ProcessSignal>) => void
            readonly unregister: () => void
          }>
        | undefined
      let closed = false
      const handlers = new Map<NodeSignal, () => void>()
      const settlePending = (
        result: IteratorResult<ProcessSignal>
      ): boolean => {
        const request = pending
        if (request === undefined) return false
        pending = undefined
        request.unregister()
        request.resolve(result)
        return true
      }
      const enqueue = (signal: ProcessSignal): void => {
        if (closed) return
        if (queue.some((queued) => queued.tag === signal.tag)) return
        if (settlePending({ done: false, value: signal })) return
        queue.push(signal)
      }
      for (const signal of unique) {
        const name = signalNames[signal.tag]
        const receive = () => enqueue(signalForTag(signal.tag))
        const handler =
          name === "SIGINT" || name === "SIGTERM"
            ? onceTogether(receive)
            : receive
        handlers.set(name, handler)
        nodeProcess.on(name, handler)
      }
      let unregisterClose = (): void => undefined
      const close = (): void => {
        if (closed) return
        closed = true
        unregisterClose()
        for (const [name, handler] of handlers) nodeProcess.off(name, handler)
        handlers.clear()
        settlePending({ done: true, value: undefined })
        queue.length = 0
      }
      unregisterClose = context.onCancel(close)
      return {
        pull: async (pullContext: EffectContext) => {
          if (closed) return { done: true, value: undefined } as const
          if (queue.length > 0) {
            return {
              done: false,
              value: queue.shift() as ProcessSignal,
            } as const
          }
          return await new Promise<IteratorResult<ProcessSignal>>((resolve) => {
            let unregister = (): void => undefined
            pending = Object.freeze({
              resolve,
              get unregister() {
                return unregister
              },
            })
            unregister = pullContext.onCancel(() => {
              settlePending({ done: true, value: undefined })
            })
          })
        },
        close,
      }
    }
  )
}

export type ProcessSignalMode = "cancel" | "forward"

export type ProcessShutdown = Readonly<{
  readonly close: () => Promise<void>
  readonly exitCode: () => number | undefined
}>

export function installProcessShutdown(
  execution: EffectExecution,
  options: Readonly<{
    readonly mode: ProcessSignalMode
    readonly graceMs: number
  }>
): ProcessShutdown {
  let closed = false
  const reservesSignals = options.mode === "cancel"
  if (reservesSignals) cancelShutdownInstallations += 1
  let firstSignal: NodeSignal | undefined
  let cancellation: Promise<void> | undefined
  let stopTimer: (() => void) | undefined
  const listeners: ReadonlyArray<readonly [NodeSignal, () => void]> = (
    ["SIGINT", "SIGTERM"] as const
  ).map((name) => {
    const handler = onceTogether((): void => {
      if (closed) return
      if (firstSignal !== undefined) {
        forceExit(name, "second termination signal")
        return
      }
      firstSignal = name
      if (options.mode !== "cancel") return
      cancellation = execution.cancel()
      stopTimer = startTimer(Math.max(0, options.graceMs), () => {
        forceExit(name, "shutdown grace period expired")
      })
      void cancellation
        .finally(() => {
          stopTimer?.()
          stopTimer = undefined
        })
        .catch(() => undefined)
    })
    nodeProcess.on(name, handler)
    return [name, handler] as const
  })
  return Object.freeze({
    exitCode: () =>
      firstSignal === undefined ? undefined : exitCodeForSignal(firstSignal),
    async close() {
      if (closed) {
        await cancellation
        return
      }
      closed = true
      for (const [name, handler] of listeners) nodeProcess.off(name, handler)
      stopTimer?.()
      stopTimer = undefined
      if (reservesSignals) cancelShutdownInstallations -= 1
      await cancellation
    },
  })
}

function forceExit(signal: NodeSignal, reason: string): void {
  try {
    // The host opens standard error without blocking on first use. A full pipe
    // then fails the write below instead of keeping the program alive.
    void nodeProcess.stderr
    // The exit does not wait for a stream, so the text goes to the file.
    writeSync(2, `Seseragi forced termination: ${reason}\n`)
  } catch {
    // Standard error can be closed. The program still stops.
  }
  nodeProcess.exit(exitCodeForSignal(signal))
}

function exitCodeForSignal(signal: NodeSignal): number {
  return signal === "SIGTERM" ? 143 : 130
}
