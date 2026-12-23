import {
  attemptInputPull,
  type ChildEvent,
  type ChildExitStatus,
  type ChildInput,
  type ChildProcessError,
  type ChildProcesses,
  ChildStderr,
  ChildStderrChunk,
  ChildStdout,
  ChildStdoutChunk,
  type ProviderCapturedProcess,
  type ProviderCommand,
} from "./child-process"
import {
  type Effect,
  EffectCancellation,
  type EffectContext,
  fail,
  mapError,
} from "./effect"
import { pathFromProvider } from "./path"
import type { ProcessSignal } from "./process"
import {
  invokeProviderOperation,
  openProviderSubscription,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderLogicalType,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { type ServiceResult, serviceFailure, serviceSuccess } from "./service"
import type { Stream, StreamCursor } from "./stream"
import { type Either, Left, Right } from "./sum"

const named = (identity: string) =>
  Object.freeze({ kind: "named", identity } as const)
const primitive = (name: "bytes" | "int" | "string") =>
  Object.freeze({ kind: "primitive", name } as const)
const record = (
  fields: ReadonlyArray<Readonly<{ name: string; type: ProviderLogicalType }>>
) => Object.freeze({ kind: "record", fields: Object.freeze(fields) } as const)

const commandType = named("std/child-process::CommandRequest")
const errorType = named("std/child-process::ChildProcessError")
const capturedType = named("std/child-process::CapturedProcess")
const statusType = named("std/child-process::ChildExitStatus")
const eventType = named("std/child-process::ChildEvent")
const streamingFailureType = named("std/child-process::StreamingFailure")

const runCapturedContract = operation(
  "runCaptured",
  "one-shot",
  record([
    { name: "command", type: commandType },
    { name: "input", type: primitive("bytes") },
    { name: "limitBytes", type: primitive("int") },
  ]),
  capturedType,
  errorType
)
const runInheritedContract = operation(
  "runInherited",
  "one-shot",
  commandType,
  statusType,
  errorType
)
const runStreamingContract = operation(
  "runStreaming",
  "subscription",
  commandType,
  eventType,
  streamingFailureType
)

export function createProviderChildProcesses(
  loaded: LoadedProviderEntry,
  applicationDirectory?: string
): ChildProcesses {
  if (loaded.service !== "std/child-process::ChildProcesses") {
    throw new TypeError(
      "resolved provider does not implement std/child-process::ChildProcesses"
    )
  }
  // Only decoded subscription failures enter the Effect failure channel.
  const streamingFailures = new WeakSet<object>()
  const codecs = codecsFor(streamingFailures)
  return Object.freeze({
    async runCaptured(
      command: ProviderCommand,
      input: Uint8Array,
      limitBytes: number,
      context: EffectContext
    ) {
      return capturedResult(
        await invokeProviderOperation({
          provider: loaded.provider,
          service: loaded.service,
          operation: runCapturedContract,
          entry: loaded.entry,
          input: {
            command: withApplicationDirectory(command, applicationDirectory),
            input,
            limitBytes,
          },
          codecs,
          context,
        })
      )
    },
    async runInherited(command: ProviderCommand, context: EffectContext) {
      return statusResult(
        await invokeProviderOperation({
          provider: loaded.provider,
          service: loaded.service,
          operation: runInheritedContract,
          entry: loaded.entry,
          input: withApplicationDirectory(command, applicationDirectory),
          codecs,
          context,
        })
      )
    },
    async openStreaming<Environment, Failure>(
      input: Stream<Environment, Failure, ChildInput>,
      command: ProviderCommand,
      environment: Environment,
      context: EffectContext
    ): Promise<StreamCursor<ChildEvent>> {
      const inputCursor = await mapError((error: Failure) => Left(error), (() =>
        input.open(environment, context)) as Effect<
        Environment,
        Failure,
        StreamCursor<ChildInput>
      >)(environment, context)
      let inputDefect: Readonly<{ cause: unknown }> | undefined
      let inputStopped = false
      const source = openProviderSubscription({
        provider: loaded.provider,
        service: loaded.service,
        operation: runStreamingContract,
        entry: loaded.entry,
        input: withApplicationDirectory(command, applicationDirectory),
        codecs,
        context,
        attachment: Object.freeze({
          next: () =>
            attemptInputPull(inputCursor, environment, context).then(
              (result) =>
                result.tag === "Left"
                  ? Object.freeze({
                      kind: "failure" as const,
                      error: result.value,
                    })
                  : Object.freeze({
                      kind: "result" as const,
                      value: result.value,
                    }),
              (cause: unknown) => {
                // The provider only sees a rejected pull, so a defect is kept
                // to end the run. An input cancelled from inside stays a
                // failure, and what a stopped input still raises does not
                // matter.
                if (!inputStopped && !(cause instanceof EffectCancellation)) {
                  inputDefect ??= { cause }
                }
                throw cause
              }
            ),
          close: () => {
            inputStopped = true
            return inputCursor.close()
          },
        }),
      })
      let closing: Promise<void> | undefined
      const close = (): Promise<void> => {
        closing ??= Promise.allSettled([
          source.close(),
          inputCursor.close(),
        ]).then((outcomes) => {
          const failed = outcomes.find(
            (outcome): outcome is PromiseRejectedResult =>
              outcome.status === "rejected"
          )
          if (failed !== undefined) throw failed.reason
        })
        return closing
      }
      return Object.freeze({
        async next() {
          try {
            return (await source.pull(context)) as IteratorResult<ChildEvent>
          } catch (error) {
            if (inputDefect !== undefined) throw inputDefect.cause
            if (
              typeof error === "object" &&
              error !== null &&
              streamingFailures.has(error)
            ) {
              return fail(error as Either<Failure, ChildProcessError>)(
                environment,
                context
              )
            }
            throw error
          }
        },
        close,
      })
    },
  }) as unknown as ChildProcesses
}

function withApplicationDirectory(
  command: ProviderCommand,
  applicationDirectory?: string
): ProviderCommand {
  if (
    command.hasDirectory ||
    applicationDirectory === undefined ||
    applicationDirectory.length === 0
  ) {
    return command
  }
  return Object.freeze({
    ...command,
    directory: applicationDirectory,
    hasDirectory: true,
  })
}

function operation(
  name: string,
  kind: ProviderOperationContract["kind"],
  input: ProviderLogicalType,
  success: ProviderLogicalType,
  failure: ProviderLogicalType
): ProviderOperationContract {
  return Object.freeze({
    identity: `std/child-process::ChildProcesses#${name}`,
    kind,
    input,
    success,
    failure,
  })
}

function codecsFor(streamingFailures: WeakSet<object>): ProviderCodecRegistry {
  return new ProviderCodecRegistry([
    namedCodec(commandType.identity, validateCommand),
    namedCodec(errorType.identity, validateError),
    namedCodec(capturedType.identity, validateCaptured),
    namedCodec(statusType.identity, validateStatus),
    namedCodec(eventType.identity, validateEvent),
    namedCodec(streamingFailureType.identity, (value) => {
      const failure = validateStreamingFailure(value)
      streamingFailures.add(failure)
      return failure
    }),
  ])
}

function namedCodec(identity: string, validate: (value: unknown) => unknown) {
  return { identity, encode: validate, decode: validate }
}

function capturedResult(
  outcome: ProviderBridgeOutcome
): ServiceResult<ChildProcessError, ProviderCapturedProcess> {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    // The bridge has already decoded the declared failure, including Path.
    return serviceFailure(outcome.failure as ChildProcessError)
  }
  return serviceSuccess(validateCaptured(outcome.value))
}

function statusResult(
  outcome: ProviderBridgeOutcome
): ServiceResult<ChildProcessError, ChildExitStatus> {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    return serviceFailure(outcome.failure as ChildProcessError)
  }
  return serviceSuccess(validateStatus(outcome.value))
}

function validateCommand(value: unknown): ProviderCommand {
  if (typeof value !== "object" || value === null) invalid("command")
  const command = value as ProviderCommand
  if (
    (command.executable?.tag !== "search-path" &&
      command.executable?.tag !== "path") ||
    typeof command.executable.value !== "string" ||
    command.executable.value.length === 0 ||
    (command.executable.tag === "path" &&
      command.executable.value.includes("\0")) ||
    (command.executable.tag === "search-path" &&
      (command.executable.value.includes("/") ||
        command.executable.value.includes("\\"))) ||
    !Array.isArray(command.arguments) ||
    command.arguments.some(
      (argument) => typeof argument !== "string" || argument.includes("\0")
    ) ||
    typeof command.directory !== "string" ||
    typeof command.hasDirectory !== "boolean" ||
    (command.hasDirectory &&
      (command.directory.length === 0 || command.directory.includes("\0"))) ||
    typeof command.clearEnvironment !== "boolean" ||
    !Array.isArray(command.environment) ||
    command.environment.some(
      (entry) =>
        typeof entry !== "object" ||
        entry === null ||
        typeof entry.name !== "string" ||
        entry.name.includes("\0") ||
        typeof entry.value !== "string" ||
        entry.value.includes("\0") ||
        typeof entry.unset !== "boolean"
    ) ||
    !Number.isSafeInteger(command.terminationGraceMilliseconds) ||
    command.terminationGraceMilliseconds < 0 ||
    !Number.isSafeInteger(command.outputBufferChunks) ||
    command.outputBufferChunks <= 0
  ) {
    invalid("command")
  }
  return Object.freeze({
    executable: Object.freeze({ ...command.executable }),
    arguments: Object.freeze([...command.arguments]),
    directory: command.directory,
    hasDirectory: command.hasDirectory,
    clearEnvironment: command.clearEnvironment,
    environment: Object.freeze(
      command.environment.map((entry) => Object.freeze({ ...entry }))
    ),
    terminationGraceMilliseconds: command.terminationGraceMilliseconds,
    outputBufferChunks: command.outputBufferChunks,
  })
}

function validateCaptured(value: unknown): ProviderCapturedProcess {
  if (typeof value !== "object" || value === null) invalid("captured result")
  const captured = value as ProviderCapturedProcess
  if (
    !(captured.stdout instanceof Uint8Array) ||
    !(captured.stderr instanceof Uint8Array)
  ) {
    invalid("captured result")
  }
  return Object.freeze({
    status: validateStatus(captured.status),
    stdout: new Uint8Array(captured.stdout),
    stderr: new Uint8Array(captured.stderr),
  })
}

function validateStatus(value: unknown): ChildExitStatus {
  if (typeof value !== "object" || value === null) invalid("exit status")
  const status = value as ChildExitStatus
  if (
    status.tag === "ChildExited" &&
    Number.isSafeInteger(status.value) &&
    status.value >= 0
  ) {
    return Object.freeze({ tag: status.tag, value: status.value })
  }
  if (status.tag === "ChildSignaled" && validSignal(status.value)) {
    return Object.freeze({
      tag: status.tag,
      value: Object.freeze({ tag: status.value.tag }),
    })
  }
  if (
    status.tag === "ChildHostTerminated" &&
    typeof status.value === "string"
  ) {
    return Object.freeze({ tag: status.tag, value: status.value })
  }
  return invalid("exit status")
}

function validateEvent(value: unknown): ChildEvent {
  if (typeof value !== "object" || value === null) invalid("child event")
  const event = value as ChildEvent
  if (
    (event.tag === "ChildStdoutChunk" || event.tag === "ChildStderrChunk") &&
    event.value instanceof Uint8Array
  ) {
    return event.tag === "ChildStdoutChunk"
      ? ChildStdoutChunk(event.value)
      : ChildStderrChunk(event.value)
  }
  if (event.tag === "ChildExitedWith") {
    return Object.freeze({ tag: event.tag, value: validateStatus(event.value) })
  }
  return invalid("child event")
}

function readClosedRecord(
  value: unknown,
  keys: ReadonlyArray<string>,
  subject: string
): Record<string, unknown> {
  if (typeof value !== "object" || value === null) invalid(subject)
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null) invalid(subject)
  const ownKeys = Reflect.ownKeys(value)
  if (ownKeys.length !== keys.length) invalid(subject)
  const expected = new Set(keys)
  const record = Object.create(null) as Record<string, unknown>
  for (const key of ownKeys) {
    if (typeof key !== "string" || !expected.has(key)) invalid(subject)
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (descriptor === undefined || !("value" in descriptor)) invalid(subject)
    record[key] = descriptor.value
  }
  return record
}

function validateStreamingFailure(
  value: unknown
): Either<unknown, ChildProcessError> {
  if (typeof value !== "object" || value === null) {
    return Right(validateError(value))
  }
  const failure = readClosedRecord(
    value,
    ["kind", "error"],
    "streaming failure"
  )
  if (failure.kind === "input") {
    return Left(failure.error)
  }
  if (failure.kind === "child") {
    return Right(validateError(failure.error))
  }
  return invalid("streaming failure")
}

function validateError(value: unknown): ChildProcessError {
  if (typeof value !== "object" || value === null) invalid("child failure")
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null) invalid("child failure")
  const tagDescriptor = Object.getOwnPropertyDescriptor(value, "tag")
  if (tagDescriptor === undefined || !("value" in tagDescriptor)) {
    invalid("child failure")
  }
  const tag = tagDescriptor.value
  if (tag === "ChildInputAfterClose") {
    readClosedRecord(value, ["tag"], "child failure")
    return Object.freeze({ tag })
  }
  const error = readClosedRecord(value, ["tag", "value"], "child failure")
  switch (tag) {
    case "UnsupportedChildSignal":
      if (!validSignal(error.value)) invalid("child failure")
      return Object.freeze({
        tag,
        value: Object.freeze({ tag: error.value.tag }),
      })
    case "ChildInputFailed":
    case "ChildWaitFailed":
    case "ChildTerminationFailed":
      if (typeof error.value !== "string") invalid("child failure")
      return Object.freeze({ tag, value: error.value })
    case "ChildSpawnFailed": {
      const payload = readClosedRecord(
        error.value,
        ["executable", "detail"],
        "child failure"
      )
      const executable = readClosedRecord(
        payload.executable,
        ["tag", "value"],
        "child failure"
      )
      if (
        typeof payload.detail !== "string" ||
        (executable.tag !== "SearchPath" &&
          executable.tag !== "ExecutablePath") ||
        typeof executable.value !== "string"
      ) {
        invalid("child failure")
      }
      return Object.freeze({
        tag,
        value: Object.freeze({
          executable:
            executable.tag === "SearchPath"
              ? Object.freeze({
                  tag: "SearchPath" as const,
                  value: executable.value,
                })
              : Object.freeze({
                  tag: "ExecutablePath" as const,
                  value: pathFromProvider(executable.value),
                }),
          detail: payload.detail,
        }),
      })
    }
    case "ChildOutputReadFailed": {
      const payload = readClosedRecord(
        error.value,
        ["channel", "detail"],
        "child failure"
      )
      const channel = readClosedRecord(
        payload.channel,
        ["tag"],
        "child failure"
      )
      if (
        typeof payload.detail !== "string" ||
        (channel.tag !== "ChildStdout" && channel.tag !== "ChildStderr")
      ) {
        invalid("child failure")
      }
      return Object.freeze({
        tag,
        value: Object.freeze({
          channel: channel.tag === "ChildStdout" ? ChildStdout : ChildStderr,
          detail: payload.detail,
        }),
      })
    }
    case "ChildOutputLimitExceeded": {
      const payload = readClosedRecord(
        error.value,
        ["channel", "limitBytes"],
        "child failure"
      )
      const channel = readClosedRecord(
        payload.channel,
        ["tag"],
        "child failure"
      )
      if (
        typeof payload.limitBytes !== "number" ||
        !Number.isSafeInteger(payload.limitBytes) ||
        payload.limitBytes <= 0 ||
        (channel.tag !== "ChildStdout" && channel.tag !== "ChildStderr")
      ) {
        invalid("child failure")
      }
      return Object.freeze({
        tag,
        value: Object.freeze({
          channel: channel.tag === "ChildStdout" ? ChildStdout : ChildStderr,
          limitBytes: payload.limitBytes,
        }),
      })
    }
  }
  return invalid("child failure")
}

function validSignal(value: unknown): value is ProcessSignal {
  if (typeof value !== "object" || value === null) return false
  const proto = Object.getPrototypeOf(value)
  if (proto !== Object.prototype && proto !== null) return false
  const keys = Reflect.ownKeys(value)
  if (keys.length !== 1 || keys[0] !== "tag") return false
  const descriptor = Object.getOwnPropertyDescriptor(value, "tag")
  if (descriptor === undefined || !("value" in descriptor)) return false
  const tag = descriptor.value
  return (
    tag === "Interrupt" ||
    tag === "Terminate" ||
    tag === "Hangup" ||
    tag === "Quit" ||
    tag === "User1" ||
    tag === "User2"
  )
}

function invalid(subject: string): never {
  throw new TypeError(`${subject} is invalid`)
}
