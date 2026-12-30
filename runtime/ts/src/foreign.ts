import {
  type Decimal,
  format as formatDecimal,
  parse as parseDecimal,
} from "./decimal"
import {
  awaitEffectValue,
  awaitHost,
  type Effect,
  EffectCancellation,
  type EffectContext,
  fail,
  isEffectCancellation,
  mapError,
  passWait,
  reachCheckpoint,
  registerResourceFinalizer,
} from "./effect"
import { originalPosition } from "./host-source-map"
import {
  type RuntimeSource,
  runtimeDefectMessage,
  runtimeDefectSource,
} from "./runtime-diagnostic"
import { Just, type Maybe, Nothing } from "./sum"

export { defectWithSuppressed } from "./cleanup-defect"

export type RuntimeDiagnosticFrame = Readonly<{
  readonly language: "typescript" | "seseragi" | "interop"
  /** The name in the source, or null when the frame has none. */
  readonly function: string | null
  readonly uri: string | null
  readonly range: Readonly<{
    readonly start: number
    readonly end: number
  }> | null
  readonly generated: boolean
}>

export type JsErrorPhase =
  | "ModuleLoad"
  | "BindingLookup"
  | "SynchronousThrow"
  | "PromiseRejection"

export type JsError = Readonly<{
  readonly phase: JsErrorPhase
  readonly message: string
  readonly cause: unknown
  readonly hostStack?: string
  readonly observedStack?: string
  readonly initiatedFrame?: RuntimeDiagnosticFrame
  readonly observedFrame?: RuntimeDiagnosticFrame
  readonly adapterFrame: Readonly<{
    readonly language: "interop"
    readonly function: string | null
    readonly generated: true
  }>
}>

/**
 * An error the generated boundary raises itself, such as a missing binding or
 * a value of the wrong type. Its stack only has runtime frames.
 */
class BoundaryError extends TypeError {}

export type JsUnknown = unknown
export type JsNullOr<Value> = Value | null
export type JsNullable<Value> = Value | null | undefined

/** `Js.nullableToMaybe` (spec 7.8): null and undefined become Nothing. */
export function nullableToMaybe<Value>(value: JsNullable<Value>): Maybe<Value> {
  return value === null || value === undefined ? Nothing : Just(value)
}

/** `Js.nullOrToMaybe` (spec 7.8): null becomes Nothing. */
export function nullOrToMaybe<Value>(value: JsNullOr<Value>): Maybe<Value> {
  return value === null ? Nothing : Just(value)
}

/** `Js.undefinedOrToMaybe` (spec 7.8): undefined becomes Nothing. */
export function undefinedOrToMaybe<Value>(
  value: JsUndefinedOr<Value>
): Maybe<Value> {
  return value === undefined ? Nothing : Just(value)
}

/** `Js.maybeToNullOr` (spec 7.8): Nothing becomes null. */
export function maybeToNullOr<Value>(value: Maybe<Value>): JsNullOr<Value> {
  return value.tag === "Just" ? value.value : null
}

/** `Js.maybeToUndefinedOr` (spec 7.8): Nothing becomes undefined. */
export function maybeToUndefinedOr<Value>(
  value: Maybe<Value>
): JsUndefinedOr<Value> {
  return value.tag === "Just" ? value.value : undefined
}

export type JsUndefinedOr<Value> = Value | undefined
export type JsPromise<Value> = PromiseLike<Value>
export type JsObject = object
export type JsNumber = number
export type JsString = string
export type JsNull = null
export type JsUndefined = undefined
export type JsMutableArray<Value> = Array<Value>
export type JsCallback<Arguments, Result> = (arguments_: Arguments) => Result

/**
 * Lifetime of a callback passed to a foreign host binding.
 *
 * - `"during-call"`: closed when the synchronous foreign call returns or throws.
 * - `"until-settled"`: closed once the bridge observes completion (`await`
 *   resumption, including cancellation unwind via `finally`), not
 *   synchronously when the host Promise calls `resolve()`.
 * - `"retained"`: stays open until explicitly released.
 *
 * Note: wrapped callbacks do not preserve JavaScript function identity
 * (`===`). APIs like `removeEventListener` must pair registration with an
 * explicit release handle rather than passing a fresh wrapped function.
 */
export type CallbackLifetime = "during-call" | "until-settled" | "retained"
export type CallbackInvocation = "sync" | "promise"

/**
 * Releases a callback boundary by blocking new calls first, then invoking
 * `hostRelease`.
 *
 * - Blocking before `hostRelease` ensures a synchronous re-entrant callback
 *   during host teardown fails with `CallbackReleasedError` instead of
 *   entering user code.
 * - If `hostRelease` throws or rejects, the failure is remembered and
 *   re-raised on subsequent calls so a failed release is never masked as a
 *   successful idempotent no-op.
 */
export function createCallbackReleaser(
  blockNewCalls: () => void,
  hostRelease: () => void | Promise<void>
): () => void | Promise<void> {
  let state: "open" | "releasing" | "released" | "failed" = "open"
  let failure: unknown
  let inflight: Promise<void> | undefined
  return () => {
    if (state === "released") return undefined
    if (state === "failed") throw failure
    if (state === "releasing") return inflight
    blockNewCalls()
    state = "releasing"
    try {
      const result = hostRelease()
      if (isPromiseLike(result)) {
        inflight = Promise.resolve(result).then(
          () => {
            state = "released"
            inflight = undefined
          },
          (error: unknown) => {
            state = "failed"
            failure = error
            inflight = undefined
            throw error
          }
        )
        return inflight
      }
      state = "released"
      return undefined
    } catch (error: unknown) {
      state = "failed"
      failure = error
      throw error
    }
  }
}

export type CallbackReleasedHandler = (error: CallbackReleasedError) => void

let callbackReleasedHandler: CallbackReleasedHandler | undefined

/**
 * Registers an optional runtime defect hook notified whenever a released
 * callback is invoked. Passing `undefined` clears the hook.
 *
 * Errors thrown by the hook are ignored so they never mask
 * `CallbackReleasedError`.
 */
export function setCallbackReleasedHandler(
  handler: CallbackReleasedHandler | undefined
): void {
  callbackReleasedHandler = handler
}

function notifyCallbackReleased(error: CallbackReleasedError): void {
  if (callbackReleasedHandler === undefined) return
  try {
    callbackReleasedHandler(error)
  } catch {
    // Diagnostic hook failures must never mask CallbackReleasedError.
  }
}

/**
 * Runs `use` while a retained callback scope is active, then blocks new
 * callbacks and calls `hostRelease` in `finally`.
 *
 * If `use` succeeds and `hostRelease` fails, the release failure is thrown.
 * If both fail, the original error from `use` wins.
 */
export async function withRetainedCallback<Result>(
  scope: CallbackScope,
  hostRelease: () => void | Promise<void>,
  use: () => Result | Promise<Result>
): Promise<Result> {
  const release = createCallbackReleaser(() => scope.releaseAll(), hostRelease)
  let hasError = false
  let value!: Result
  try {
    value = await use()
  } catch (error: unknown) {
    hasError = true
    try {
      await release()
    } catch {
      // Preserve the primary error thrown by `use`.
    }
    throw error
  }
  if (!hasError) {
    await release()
  }
  return value
}

export class CallbackReleasedError extends Error {
  readonly symbol: string
  readonly parameter: string
  readonly lifetime: CallbackLifetime

  constructor(symbol: string, parameter: string, lifetime: CallbackLifetime) {
    super(
      `callback \`${parameter}\` of \`${symbol}\` (${lifetime}) was called after release`
    )
    this.name = "CallbackReleasedError"
    this.symbol = symbol
    this.parameter = parameter
    this.lifetime = lifetime
  }
}

export type CallbackScope = Readonly<{
  readonly symbol: string
  readonly register: (lifetime: CallbackLifetime, release: () => void) => void
  readonly releaseDuringCall: () => void
  readonly releaseUntilSettled: () => void
  readonly releaseAll: () => void
}>

export function createCallbackScope(symbol = "foreign"): CallbackScope {
  const duringCall: Array<() => void> = []
  const untilSettled: Array<() => void> = []
  const retained: Array<() => void> = []
  const drain = (hooks: Array<() => void>) => {
    for (const release of hooks.splice(0)) {
      release()
    }
  }
  return {
    symbol,
    register(lifetime, release) {
      if (lifetime === "during-call") {
        duringCall.push(release)
      } else if (lifetime === "until-settled") {
        untilSettled.push(release)
      } else {
        retained.push(release)
      }
    },
    releaseDuringCall() {
      drain(duringCall)
    },
    releaseUntilSettled() {
      drain(untilSettled)
    },
    releaseAll() {
      drain(duringCall)
      drain(untilSettled)
      drain(retained)
    },
  }
}

export type ForeignCodec =
  | "js-unknown"
  | "opaque"
  | "unsupported"
  | "unit"
  | "bool"
  | "char"
  | "string"
  | "int"
  | "float"
  | "bigint"
  | "decimal"
  | "bytes"
  | "js-object"
  | "js-number"
  | "js-string"
  | "js-null"
  | "js-undefined"
  | Readonly<{ readonly array: ForeignCodec }>
  | Readonly<{ readonly mutableArray: ForeignCodec }>
  | Readonly<{ readonly nullOr: ForeignCodec }>
  | Readonly<{ readonly nullable: ForeignCodec }>
  | Readonly<{ readonly undefinedOr: ForeignCodec }>
  | Readonly<{ readonly promise: ForeignCodec }>
  | Readonly<{ readonly rawCallback: true }>
  | Readonly<{ readonly tuple: ReadonlyArray<ForeignCodec> }>
  | Readonly<{
      readonly callback: Readonly<{
        readonly parameters: ReadonlyArray<ForeignCodec>
        readonly result: ForeignCodec
        readonly lifetime?: CallbackLifetime
        readonly invocation?: CallbackInvocation
        readonly parameter?: string
      }>
    }>
  | Readonly<{
      readonly record: Readonly<
        Record<
          string,
          ForeignCodec | Readonly<{ readonly optional: ForeignCodec }>
        >
      >
    }>

export type ForeignTaskModule = Readonly<{
  readonly load: () => Promise<Record<string, unknown>>
  readonly moduleUrl?: string
}>

export type ForeignPath = string | ReadonlyArray<string>
export type ForeignCallKind = "function" | "constructor" | "method" | "property"

const foreignModuleLoads = new Map<string, Promise<Record<string, unknown>>>()

export function createForeignTaskModule(
  load: () => Promise<unknown>,
  moduleUrl?: string
): ForeignTaskModule {
  let memoized: Promise<Record<string, unknown>> | undefined
  return Object.freeze({
    ...(moduleUrl === undefined ? {} : { moduleUrl }),
    load: () => {
      memoized ??=
        moduleUrl === undefined
          ? loadForeignModule(load)
          : memoizedForeignModuleLoad(moduleUrl, load)
      return memoized
    },
  })
}

function loadForeignModule(
  load: () => Promise<unknown>
): Promise<Record<string, unknown>> {
  return Promise.resolve()
    .then(load)
    .then((module) => requireNamespace(module))
}

function memoizedForeignModuleLoad(
  exactIdentity: string,
  load: () => Promise<unknown>
): Promise<Record<string, unknown>> {
  const existing = foreignModuleLoads.get(exactIdentity)
  if (existing !== undefined) return existing
  const pending = loadForeignModule(load)
  foreignModuleLoads.set(exactIdentity, pending)
  return pending
}

/** Marks the call that made a foreign Task. */
export function annotateForeignTask<Environment, Success>(
  effect: Effect<Environment, JsError, Success>,
  frame: RuntimeDiagnosticFrame
): Effect<Environment, JsError, Success> {
  return mapError(
    (error: JsError) => Object.freeze({ ...error, initiatedFrame: frame }),
    effect
  )
}

/** Marks where a `do` receives the failure of an action. The first one stays. */
export function observeForeignTask<Environment, Success>(
  effect: Effect<Environment, JsError, Success>,
  source: RuntimeSource
): Effect<Environment, JsError, Success> {
  return mapError(
    (error: JsError) =>
      error.observedFrame === undefined
        ? Object.freeze({ ...error, observedFrame: sourceFrame(source) })
        : error,
    effect
  )
}

function sourceFrame(source: RuntimeSource): RuntimeDiagnosticFrame {
  return {
    language: "seseragi",
    function: source.function ?? null,
    uri: source.uri,
    range: { start: source.start, end: source.end },
    generated: false,
  }
}

export function invokeForeignPure<Result>(
  namespace: unknown,
  member: ForeignPath,
  callKind: ForeignCallKind,
  arguments_: ReadonlyArray<unknown>,
  parameterCodecs: ReadonlyArray<ForeignCodec>,
  returnCodec: ForeignCodec,
  restParameter = false
): Result {
  const label = pathLabel(member)
  const scope = createCallbackScope(label)
  const encoded = encodeArguments(
    arguments_,
    parameterCodecs,
    restParameter,
    scope
  )
  let result: unknown
  try {
    const invocation = prepareInvocation(namespace, member, callKind, encoded)
    result = runInvocation(invocation)
  } catch (cause) {
    throw new BoundaryError(
      `foreign pure binding ${label} threw: ${runtimeDefectMessage(cause)}`,
      { cause }
    )
  } finally {
    scope.releaseDuringCall()
  }
  if (isPromiseLike(result)) {
    scope.releaseUntilSettled()
    throw new BoundaryError(
      `foreign pure binding ${label} returned PromiseLike`
    )
  }
  scope.releaseUntilSettled()
  return decodeValue(result, returnCodec, `return value of ${label}`) as Result
}

export function readForeignPureValue<Value>(
  namespace: unknown,
  member: ForeignPath,
  codec: ForeignCodec
): Value {
  return decodeValue(
    lookup(namespace, member),
    codec,
    `value ${pathLabel(member)}`
  ) as Value
}

export function invokeForeignTask<Success>(
  module: ForeignTaskModule,
  member: ForeignPath,
  callKind: ForeignCallKind,
  arguments_: ReadonlyArray<unknown>,
  parameterCodecs: ReadonlyArray<ForeignCodec>,
  returnCodec: ForeignCodec,
  restParameter = false,
  callbackScope?: CallbackScope
): Effect<unknown, JsError, Success> {
  const label = pathLabel(member)
  const observedStack = new Error(`foreign task ${label} observed`).stack
  return async (environment, context) => {
    let namespace: Record<string, unknown>
    try {
      if (context !== undefined) reachCheckpoint(context)
      namespace = await awaitTask(module.load(), context)
      // The call of the host function starts here.
      if (context !== undefined) reachCheckpoint(context)
    } catch (cause) {
      if (isEffectCancellation(cause)) throw cause
      return fail(jsError("ModuleLoad", cause, observedStack))(
        environment,
        context
      )
    }

    const scope = callbackScope ?? createCallbackScope(label)
    let encoded: ReadonlyArray<unknown>
    try {
      encoded = encodeArguments(
        arguments_,
        parameterCodecs,
        restParameter,
        scope
      )
    } catch (cause) {
      scope.releaseAll()
      return fail(jsError("SynchronousThrow", cause, observedStack))(
        environment,
        context
      )
    }

    let invocation: ForeignInvocation
    try {
      invocation = prepareInvocation(namespace, member, callKind, encoded)
    } catch (cause) {
      scope.releaseDuringCall()
      scope.releaseUntilSettled()
      return fail(jsError("BindingLookup", cause, observedStack))(
        environment,
        context
      )
    }
    let result: unknown
    try {
      result = runInvocation(invocation)
    } catch (cause) {
      scope.releaseUntilSettled()
      return fail(jsError("SynchronousThrow", cause, observedStack))(
        environment,
        context
      )
    } finally {
      scope.releaseDuringCall()
    }
    let value = result
    if (isPromiseLike(result)) {
      try {
        value = await awaitTask(Promise.resolve(result), context)
      } catch (cause) {
        if (isEffectCancellation(cause)) throw cause
        return fail(jsError("PromiseRejection", cause, observedStack))(
          environment,
          context
        )
      } finally {
        scope.releaseUntilSettled()
      }
    } else {
      scope.releaseUntilSettled()
    }
    try {
      return decodeValue(
        value,
        returnCodec,
        `return value of ${label}`
      ) as Success
    } catch (cause) {
      return fail(jsError("SynchronousThrow", cause, observedStack))(
        environment,
        context
      )
    }
  }
}

/** How a release Task ends a registration on the host (spec 8.16). */
export type ForeignRegistrationRelease =
  | Readonly<{ readonly kind: "disposer" }>
  | Readonly<{ readonly kind: "method"; readonly name: string }>
  | Readonly<{ readonly kind: "function"; readonly path: ForeignPath }>

/** The value of a registration type: what the host returned, and its release. */
export class ForeignRegistration {
  readonly token: unknown
  readonly release: () => void | Promise<void>

  constructor(token: unknown, release: () => void | Promise<void>) {
    this.token = token
    this.release = release
  }
}

/**
 * Calls a foreign function with a `retained` callback. The callbacks stay
 * callable until the returned registration is released.
 *
 * A cancellation while the host registers waits for the host's answer and
 * releases the registration before it ends, so nothing stays registered.
 */
export function invokeForeignRegistration<Success>(
  module: ForeignTaskModule,
  member: ForeignPath,
  callKind: ForeignCallKind,
  arguments_: ReadonlyArray<unknown>,
  parameterCodecs: ReadonlyArray<ForeignCodec>,
  hostRelease: ForeignRegistrationRelease,
  restParameter = false
): Effect<unknown, JsError, Success> {
  const label = pathLabel(member)
  const observedStack = new Error(`foreign task ${label} observed`).stack
  return async (environment, context) => {
    const failWith = (phase: JsErrorPhase, cause: unknown) =>
      fail(jsError(phase, cause, observedStack))(environment, context)
    let namespace: Record<string, unknown>
    try {
      if (context !== undefined) reachCheckpoint(context)
      namespace = await awaitTask(module.load(), context)
      // The call of the host function starts here.
      if (context !== undefined) reachCheckpoint(context)
    } catch (cause) {
      if (isEffectCancellation(cause)) throw cause
      return failWith("ModuleLoad", cause)
    }

    const scope = createCallbackScope(label)
    let invocation: ForeignInvocation
    let releaseToken: (token: unknown) => void | Promise<void>
    try {
      // Look the release up first: a missing export must not leave a
      // registration that nothing can end.
      releaseToken = hostReleaser(namespace, hostRelease)
      invocation = prepareInvocation(
        namespace,
        member,
        callKind,
        encodeArguments(arguments_, parameterCodecs, restParameter, scope)
      )
    } catch (cause) {
      scope.releaseAll()
      return failWith("BindingLookup", cause)
    }

    if (context?.cancelled) {
      scope.releaseAll()
      throw new EffectCancellation()
    }
    let answer = (_result: unknown): void => undefined
    const answered = new Promise<unknown>((resolve) => {
      answer = resolve
    })
    const cleanup: { started?: Promise<void> } = {}
    const abandon = (): Promise<void> => {
      scope.releaseAll()
      // A rejection means that the host did not register anything.
      cleanup.started ??= answered.then(
        (late) => releaseToken(late),
        () => undefined
      )
      return cleanup.started
    }
    const settled = () => abandon().catch(() => undefined)
    // Both are registered before the host runs, because the host may cancel
    // while it registers. The cancellation starts the cleanup at once and
    // waits for it. The scope reports its failure: a host that could not
    // release what the program never got is a defect, as in any finalizer.
    const unregister = context?.onCancel(settled)
    const finalizer = context && registerResourceFinalizer(context, abandon)
    const finish = (): void => {
      unregister?.()
      finalizer?.unregister()
    }

    let token: unknown
    try {
      token = runInvocation(invocation)
    } catch (cause) {
      answer(Promise.reject(cause))
      // Nothing may be waiting for the answer.
      answered.catch(() => undefined)
      finish()
      scope.releaseAll()
      return failWith("SynchronousThrow", cause)
    }
    scope.releaseDuringCall()
    answer(token)
    try {
      if (isPromiseLike(token)) token = await awaitTask(answered, context)
      // A cancellation between the host's answer and this line already
      // releases the registration, so it must not reach the program.
      if (cleanup.started !== undefined) throw new EffectCancellation()
    } catch (cause) {
      if (isEffectCancellation(cause)) {
        await settled()
        unregister?.()
        throw cause
      }
      finish()
      scope.releaseAll()
      return failWith("PromiseRejection", cause)
    }
    finish()
    scope.releaseUntilSettled()
    if (hostRelease.kind === "disposer" && typeof token !== "function") {
      scope.releaseAll()
      return failWith(
        "SynchronousThrow",
        new BoundaryError(
          `return value of ${label} must be a disposer function`
        )
      )
    }
    return new ForeignRegistration(
      token,
      createCallbackReleaser(
        () => scope.releaseAll(),
        () => releaseToken(token)
      )
    ) as Success
  }
}

/** The release Task of a registration. Every call after the first is a no-op. */
export function releaseForeignRegistration(
  registration: unknown,
  member: ForeignPath
): Effect<unknown, JsError, undefined> {
  const label = pathLabel(member)
  const observedStack = new Error(`foreign task ${label} observed`).stack
  return async (environment, context) => {
    const failWith = (phase: JsErrorPhase, cause: unknown) =>
      fail(jsError(phase, cause, observedStack))(environment, context)
    if (!(registration instanceof ForeignRegistration)) {
      return failWith(
        "BindingLookup",
        new BoundaryError(`argument 1 of ${label} is not a registration`)
      )
    }
    let pending: void | Promise<void>
    try {
      pending = registration.release()
    } catch (cause) {
      return failWith("SynchronousThrow", cause)
    }
    try {
      await pending
    } catch (cause) {
      return failWith("PromiseRejection", cause)
    }
    return undefined
  }
}

function hostReleaser(
  namespace: unknown,
  release: ForeignRegistrationRelease
): (token: unknown) => void | Promise<void> {
  const settle = (result: unknown): void | Promise<void> =>
    isPromiseLike(result)
      ? Promise.resolve(result).then(() => undefined)
      : undefined
  if (release.kind === "function") {
    const target = lookup(namespace, release.path)
    if (typeof target !== "function") {
      throw new BoundaryError(
        `foreign release function ${pathLabel(release.path)} is not callable`
      )
    }
    return (token) => settle(Reflect.apply(target, undefined, [token]))
  }
  if (release.kind === "disposer") {
    return (token) => {
      if (typeof token !== "function") {
        throw new BoundaryError("foreign disposer is not callable")
      }
      return settle(Reflect.apply(token, undefined, []))
    }
  }
  const { name } = release
  return (token) => {
    const target =
      (typeof token === "object" || typeof token === "function") &&
      token !== null
        ? Reflect.get(token, name)
        : undefined
    if (typeof target !== "function") {
      throw new BoundaryError(`foreign release method ${name} is not callable`)
    }
    return settle(Reflect.apply(target, token, []))
  }
}

async function awaitTask<Value>(
  value: Promise<Value>,
  context: EffectContext | undefined
): Promise<Value> {
  if (context === undefined) return await value
  try {
    return await awaitHost(awaitEffectValue(value, context), context)
  } finally {
    const turn = passWait(context)
    if (turn !== undefined) await turn
  }
}

function jsError(
  phase: JsErrorPhase,
  cause: unknown,
  observedStack: string | undefined
): JsError {
  return Object.freeze({
    phase,
    message: hostErrorMessage(cause),
    cause,
    ...(cause instanceof Error && cause.stack !== undefined
      ? { hostStack: cause.stack }
      : {}),
    ...(observedStack === undefined ? {} : { observedStack }),
    adapterFrame: Object.freeze({
      language: "interop",
      function: labelFromObservedStack(observedStack),
      generated: true,
    }),
  })
}

/** A host can throw any value, also one that `String` rejects. */
function hostErrorMessage(cause: unknown): string {
  try {
    const message =
      typeof cause === "object" && cause !== null && "message" in cause
        ? cause.message
        : undefined
    return typeof message === "string" ? message : String(cause)
  } catch {
    return "the host threw a value that has no text"
  }
}

function labelFromObservedStack(stack: string | undefined): string | null {
  const match = stack?.match(/foreign task ([^ ]+) observed/)
  return match?.[1] ?? null
}

// Only display logical source identities. A host stack can contain paths,
// URL credentials or query strings even in the function-name position.
/** The path of a URI that is safe to write to a terminal. */
function displayedPath(uri: unknown): string | undefined {
  const path = typeof uri === "string" ? uri.split(/[?#]/)[0] : undefined
  return path &&
    /^(?:package|seseragi):\/\/[\p{L}\p{N}@_.-]+(?:\/[\p{L}\p{N}@_.-]+)*$/u.test(
      path
    ) &&
    !path.split("/").includes("..")
    ? path
    : undefined
}

function frameText(
  frame: RuntimeDiagnosticFrame,
  internals: boolean
): string | undefined {
  const { language, function: fn, uri, range, generated } = frame
  if (
    language !== "typescript" &&
    language !== "seseragi" &&
    language !== "interop"
  )
    return undefined
  if (typeof generated !== "boolean") return undefined
  let span = ""
  if (range !== null) {
    const { start, end } = range
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(end) ||
      start < 0 ||
      end < start
    )
      return undefined
    span = `:${start}-${end}`
  }
  const name =
    typeof fn === "string" && /^[\p{L}\p{N}_.$'-]+$/u.test(fn) ? fn : "-"
  const location = displayedPath(uri) ?? "-"
  if (!internals && location === "-") {
    // A range means nothing without its file, nor a call without its name.
    if (name === "-" && language !== "interop") return undefined
    span = ""
  }
  return `  [${language}] ${name} ${location}${span}${generated ? " generated" : ""}`
}

/**
 * The lines below the message of a failure. Without `internals` they are the
 * calls of the user and the first foreign boundary. A defect inside Seseragi
 * has no such lines, because its message already starts with its position.
 */
export function renderDiagnosticFrames(
  value: unknown,
  kind: "Defect" | "TypedFailure",
  readSource: (url: string) => string | undefined,
  internals: boolean
): string {
  try {
    if (
      kind === "TypedFailure" &&
      (!isJsError(value) ||
        value.adapterFrame?.language !== "interop" ||
        value.adapterFrame.generated !== true)
    )
      return ""
    const unreadableMaps = new Set<string>()
    const reader = Object.assign((url: string) => readSource(url), {
      unreadableMaps,
    })
    const diagnostic =
      kind === "Defect"
        ? runtimeDefectDiagnostic(value, reader)
        : jsErrorDiagnostic(value, reader)
    const lines: string[] = []
    let boundaries = 0
    let foreign = false
    for (const group of diagnostic?.groups ?? []) {
      const frames: string[] = []
      for (const frame of group.frames) {
        const boundary = frame.language === "interop"
        if (boundary && !internals && boundaries++ > 0) continue
        const line = frameText(frame, internals)
        if (line === undefined) continue
        frames.push(line)
        foreign ||= frame.language !== "seseragi"
      }
      if (frames.length) lines.push(group.role, ...frames)
    }
    if (!internals && !foreign) return ""
    const unreadable = [...unreadableMaps].map(
      (uri) => displayedPath(uri) ?? "a host file"
    )
    for (const file of new Set(unreadable))
      lines.push(`warning: cannot read the source map of ${file}`)
    return lines.length ? `${lines.join("\n")}\n` : ""
  } catch {
    // An unreadable stack must not replace the original failure.
    return ""
  }
}

export function renderJsErrorDiagnostic(
  value: unknown,
  readSource: (url: string) => string | undefined
): string | undefined {
  return JSON.stringify(jsErrorDiagnostic(value, readSource))
}

function jsErrorDiagnostic(value: unknown, readSource: SourceReader) {
  if (!isJsError(value)) return undefined
  const thrown =
    value.cause instanceof BoundaryError
      ? [boundaryFrame(value.adapterFrame.function)]
      : hostDiagnosticFrames(value.hostStack, readSource)
  const { initiatedFrame: initiated } = value
  const observed = value.observedFrame ?? initiated
  const separate =
    initiated !== undefined &&
    observed !== undefined &&
    (initiated.uri !== observed.uri ||
      initiated.range?.start !== observed.range?.start ||
      initiated.range?.end !== observed.range?.end)
  return {
    schema: 1,
    kind: "TypedFailure",
    phase: value.phase,
    message: value.message,
    groups: [
      ...(separate ? [{ role: "Initiated", frames: [initiated] }] : []),
      { role: "Thrown", frames: thrown },
      {
        role: "Observed",
        frames: [
          ...(observed === undefined ? [] : [observed]),
          boundaryFrame(value.adapterFrame.function),
        ],
      },
    ],
  }
}

export function renderTypedFailureDiagnostic(message: string): string {
  return JSON.stringify({
    schema: 1,
    kind: "TypedFailure",
    phase: null,
    message,
    groups: [],
  })
}

export function renderRuntimeDefectDiagnostic(
  value: unknown,
  readSource: (url: string) => string | undefined
): string {
  return JSON.stringify(runtimeDefectDiagnostic(value, readSource))
}

function runtimeDefectDiagnostic(value: unknown, readSource: SourceReader) {
  const source = runtimeDefectSource(value)
  // A pure call wraps what it caught, which the host may have thrown.
  const origin =
    value instanceof BoundaryError && Object.hasOwn(value, "cause")
      ? value.cause
      : value
  let frames: ReadonlyArray<RuntimeDiagnosticFrame> = []
  if (origin instanceof BoundaryError) {
    frames = [boundaryFrame(null)]
  } else if (origin !== value) {
    if (origin instanceof Error) {
      frames = hostDiagnosticFrames(origin.stack, readSource)
    }
  } else if (source === undefined && value instanceof Error) {
    frames = stackDiagnosticFrames(value.stack, readSource).slice(0, 1)
  }
  if (source !== undefined) frames = [sourceFrame(source), ...frames]
  return {
    schema: 1,
    kind: "Defect",
    phase: null,
    message: runtimeDefectMessage(value),
    groups: [{ role: "Thrown", frames }],
  }
}

export function renderRuntimeDefectText(value: unknown): string {
  const seen = new Set<unknown>()
  const messages: string[] = []
  const render = (error: unknown): void => {
    if (seen.has(error)) return
    seen.add(error)
    if (error instanceof AggregateError && Object.hasOwn(error, "cause")) {
      render(error.cause)
      for (const suppressed of error.errors) render(suppressed)
      return
    }
    const source = runtimeDefectSource(error)
    const position =
      source === undefined
        ? ""
        : `${source.file}:${source.line}:${source.column}: `
    const label = messages.length === 0 ? "Defect" : "suppressed Defect"
    messages.push(
      `${position}Seseragi ${label}: ${runtimeDefectMessage(error)}\n`
    )
    if (
      (typeof error === "object" && error !== null) ||
      typeof error === "function"
    ) {
      const suppressed = Object.getOwnPropertyDescriptor(
        error,
        "suppressed"
      )?.value
      if (Array.isArray(suppressed)) for (const next of suppressed) render(next)
    }
  }
  render(value)
  return messages.join("")
}

export function renderCancellationDiagnostic(): string {
  return JSON.stringify({
    schema: 1,
    kind: "Cancellation",
    phase: null,
    message: "execution cancelled",
    groups: [],
  })
}

function isJsError(value: unknown): value is JsError {
  return (
    typeof value === "object" &&
    value !== null &&
    "phase" in value &&
    typeof value.phase === "string" &&
    "message" in value &&
    typeof value.message === "string" &&
    "adapterFrame" in value
  )
}

function boundaryFrame(name: string | null): RuntimeDiagnosticFrame {
  return {
    language: "interop",
    function: name,
    uri: null,
    range: null,
    generated: true,
  }
}

/** `unreadableMaps` gets the files whose source map is missing or broken. */
type SourceReader = ((url: string) => string | undefined) & {
  readonly unreadableMaps?: Set<string>
}

type StackLine = Readonly<{
  name: string | null
  url: string
  line: number
  column: number
}>

// Reads `at name (url:1:2)`, `at new Name (url:1:2)`, `at async name (…)` and,
// for a function without a name, `at url:1:2`. The innermost call is first.
function stackLines(stack: string | undefined): StackLine[] {
  const lines: StackLine[] = []
  for (const text of (stack ?? "").split("\n")) {
    const match =
      /^\s*at\s+(?:async\s+)?(?:(?:new\s+)?(.+?)\s+\((.+):(\d+):(\d+)\)|([^\s(]+):(\d+):(\d+))$/.exec(
        text
      )
    if (match === null) continue
    const [, call, callUrl, callLine, callColumn, ...bare] = match
    const [bareUrl, bareLine, bareColumn] = bare
    const name = call?.replace(/\s+\[as .*\]$/, "")
    lines.push({
      name: name === undefined || name === "<anonymous>" ? null : name,
      url: callUrl ?? bareUrl ?? "",
      line: Number(callLine ?? bareLine),
      column: Number(callColumn ?? bareColumn),
    })
  }
  return lines
}

/** The calls of the host, from the one the boundary made to the one that threw. */
function hostDiagnosticFrames(
  stack: string | undefined,
  readSource: SourceReader
): RuntimeDiagnosticFrame[] {
  const lines = stackLines(stack)
  // A bundle can hold the host and this runtime in one file. Only the name of
  // the call tells them apart there, and a minified one does not.
  const runtime = stackLines(new Error().stack)[0]?.url
  const boundary = lines.findIndex(
    ({ name, url }) =>
      url === runtime && (name === "runInvocation" || url !== lines[0]?.url)
  )
  const host =
    boundary === -1 && lines[0]?.url === runtime
      ? lines.slice(0, 1)
      : lines.slice(0, boundary === -1 ? undefined : boundary)
  return host
    .flatMap((line) => stackDiagnosticFrame(line, readSource) ?? [])
    .reverse()
}

function stackDiagnosticFrames(
  stack: string | undefined,
  readSource: SourceReader
): RuntimeDiagnosticFrame[] {
  return stackLines(stack).flatMap(
    (line) => stackDiagnosticFrame(line, readSource) ?? []
  )
}

function stackDiagnosticFrame(
  { name, url, line, column }: StackLine,
  readSource: SourceReader
): RuntimeDiagnosticFrame | undefined {
  const source = readSource(url)
  if (source === undefined) return undefined
  const range = lineRange(source, line)
  if (range === undefined) return undefined
  const uri = packageUri(url)
  const generated = {
    language: "typescript",
    function: name,
    uri,
    range,
    generated: false,
  } as const
  const root = packageRoot(uri)
  if (root === undefined) return generated
  try {
    const original = originalPosition(
      source,
      url,
      line,
      column,
      readSource,
      (candidate) => packageRoot(packageUri(candidate)) === root
    )
    if (original === undefined) return generated
    const { text } = original
    const mapped = text === undefined ? null : lineRange(text, original.line)
    if (mapped === undefined) throw new Error("source map is invalid")
    return { ...generated, uri: packageUri(original.url), range: mapped }
  } catch {
    readSource.unreadableMaps?.add(uri as string)
    return generated
  }
}

/** The bytes of a one-based line, without its indentation and semicolon. */
function lineRange(
  source: string,
  line: number
): Readonly<{ start: number; end: number }> | undefined {
  const lines = source.split("\n")
  const statement = lines[line - 1]
  if (statement === undefined) return undefined
  const size = (text: string) => new TextEncoder().encode(text).length
  const leading = statement.length - statement.trimStart().length
  const before = lines.slice(0, line - 1).map((text) => `${text}\n`)
  const start = size(before.join("") + statement.slice(0, leading))
  return { start, end: start + size(statement.trim().replace(/;$/, "")) }
}

/**
 * The part of a package URI that names the package. A decoded URI can hold
 * `..` or a backslash that leaves the package, so it belongs to none.
 */
function packageRoot(uri: string | null): string | undefined {
  if (uri === null || uri.includes("\\") || uri.split("/").includes(".."))
    return undefined
  return uri.match(/^package:\/\/[^/]+\/[^/]+\//)?.[0]
}

function packageUri(url: string): string | null {
  const marker = "/dist/packages/"
  let pathname: string
  if (url.startsWith("file:")) {
    try {
      pathname = new URL(url).pathname
    } catch {
      return null
    }
  } else {
    pathname = url
  }
  const index = pathname.indexOf(marker)
  if (index === -1) return null
  try {
    return `package://${decodeURIComponent(pathname.slice(index + marker.length))}`
  } catch {
    return null
  }
}

function requireNamespace(value: unknown): Record<string, unknown> {
  if (
    (typeof value !== "object" && typeof value !== "function") ||
    value === null
  ) {
    throw new BoundaryError("foreign module did not evaluate to a namespace")
  }
  return value as Record<string, unknown>
}

function lookup(namespace: unknown, member: ForeignPath): unknown {
  const path = typeof member === "string" ? [member] : member
  let current: unknown = namespace
  for (const segment of path) {
    const object = requireNamespace(current)
    if (!Object.hasOwn(object, segment)) {
      throw new BoundaryError(
        `foreign binding ${pathLabel(path)} is missing at ${segment}`
      )
    }
    current = object[segment]
  }
  return current
}

function pathLabel(path: ForeignPath): string {
  return (typeof path === "string" ? [path] : path).join(".")
}

type ForeignInvocation =
  | Readonly<{
      readonly kind: "call"
      readonly target: (...arguments_: unknown[]) => unknown
      readonly receiver: unknown
      readonly arguments: ReadonlyArray<unknown>
    }>
  | Readonly<{
      readonly kind: "construct"
      readonly target: new (...arguments_: unknown[]) => unknown
      readonly arguments: ReadonlyArray<unknown>
    }>
  | Readonly<{ readonly kind: "value"; readonly value: unknown }>

function prepareInvocation(
  namespace: unknown,
  path: ForeignPath,
  callKind: ForeignCallKind,
  arguments_: ReadonlyArray<unknown>
): ForeignInvocation {
  const label = pathLabel(path)
  if (callKind === "function" || callKind === "constructor") {
    const target = lookup(namespace, path)
    if (typeof target !== "function") {
      throw new BoundaryError(
        `foreign ${callKind} binding ${label} is not callable`
      )
    }
    if (callKind === "constructor" && !isConstructor(target)) {
      throw new BoundaryError(
        `foreign constructor binding ${label} is not a constructor`
      )
    }
    return callKind === "constructor"
      ? {
          kind: "construct",
          target: target as new (...arguments_: unknown[]) => unknown,
          arguments: arguments_,
        }
      : {
          kind: "call",
          target: target as (...arguments_: unknown[]) => unknown,
          receiver: undefined,
          arguments: arguments_,
        }
  }
  if (arguments_.length === 0) {
    throw new BoundaryError(
      `foreign ${callKind} binding ${label} requires a receiver`
    )
  }
  const [receiver, ...rest] = arguments_
  if (
    (typeof receiver !== "object" && typeof receiver !== "function") ||
    receiver === null
  ) {
    throw new BoundaryError(
      `foreign ${callKind} receiver ${label} is not an object`
    )
  }
  const key = typeof path === "string" ? path : path.at(-1)
  if (key === undefined) throw new BoundaryError("foreign member path is empty")
  const target = Reflect.get(receiver, key)
  if (callKind === "property") {
    if (rest.length !== 0) {
      throw new BoundaryError(
        `foreign property binding ${label} has extra arguments`
      )
    }
    return { kind: "value", value: target }
  }
  if (typeof target !== "function") {
    throw new BoundaryError(`foreign method binding ${label} is not callable`)
  }
  return { kind: "call", target, receiver, arguments: rest }
}

// A proxy can be constructed only when its target can. The trap keeps host code
// from running.
function isConstructor(target: object): boolean {
  try {
    Reflect.construct(new Proxy(target, { construct: () => ({}) }) as never, [])
    return true
  } catch {
    return false
  }
}

function runInvocation(invocation: ForeignInvocation): unknown {
  if (invocation.kind === "value") return invocation.value
  // Neither call may be in the tail position: Bun would drop this frame, which
  // is where a stack leaves the host. Bun also joins a `const` that is used once
  // with its `return`, so the result is assigned.
  let result: unknown
  if (invocation.kind === "construct") {
    result = Reflect.construct(invocation.target, invocation.arguments)
  } else {
    result = Reflect.apply(
      invocation.target,
      invocation.receiver,
      invocation.arguments
    )
  }
  return result
}

// With a rest parameter, the last argument is an array whose elements go to
// the host call after the other arguments (spec 7.8).
function encodeArguments(
  values: ReadonlyArray<unknown>,
  codecs: ReadonlyArray<ForeignCodec>,
  restParameter = false,
  scope?: CallbackScope
): ReadonlyArray<unknown> {
  if (values.length !== codecs.length) {
    throw new BoundaryError("foreign binding arity mismatch")
  }
  const encoded = values.map((value, index) =>
    encodeValue(
      value,
      codecs[index] ?? "unsupported",
      `argument ${index + 1}`,
      scope
    )
  )
  if (!restParameter) return encoded
  const rest = encoded.at(-1)
  if (!Array.isArray(rest)) {
    throw new BoundaryError("foreign rest argument is not an array")
  }
  return [...encoded.slice(0, -1), ...rest]
}

function encodeValue(
  value: unknown,
  codec: ForeignCodec,
  path: string,
  scope?: CallbackScope
): unknown {
  return convertValue(value, codec, path, "encode", scope)
}

function decodeValue(
  value: unknown,
  codec: ForeignCodec,
  path: string
): unknown {
  return convertValue(value, codec, path, "decode")
}

function convertValue(
  value: unknown,
  codec: ForeignCodec,
  path: string,
  direction: "encode" | "decode",
  scope?: CallbackScope
): unknown {
  if (codec === "js-unknown") return value
  if (codec === "unsupported") {
    throw new BoundaryError(`${path} uses an unsupported foreign boundary type`)
  }
  if (codec === "opaque") {
    // A registration crosses back as the value its host function returned.
    if (value instanceof ForeignRegistration) return value.token
    // A host type can stand for a string or a number, as an enum does, so any
    // value is one. An absent value is spelled in the type (spec 7.10).
    if (value === null || value === undefined) {
      invalid(path, "opaque host value")
    }
    return value
  }
  if (codec === "unit") {
    if (value !== undefined) invalid(path, "undefined")
    return undefined
  }
  if (codec === "bool") {
    if (typeof value !== "boolean") invalid(path, "boolean")
    return value
  }
  if (codec === "string") {
    if (typeof value !== "string") invalid(path, "string")
    for (const scalar of value) {
      const codePoint = scalar.codePointAt(0)!
      if (codePoint >= 0xd800 && codePoint <= 0xdfff) {
        invalid(path, "Unicode scalar string")
      }
    }
    return value
  }
  if (codec === "char") {
    const codePoint =
      typeof value === "string" ? value.codePointAt(0) : undefined
    if (
      typeof value !== "string" ||
      [...value].length !== 1 ||
      codePoint === undefined ||
      (codePoint >= 0xd800 && codePoint <= 0xdfff)
    ) {
      invalid(path, "one Unicode scalar")
    }
    return value
  }
  if (codec === "int") {
    if (typeof value !== "number" || !Number.isSafeInteger(value)) {
      invalid(path, "safe integer")
    }
    return Object.is(value, -0) ? 0 : value
  }
  if (codec === "float") {
    if (typeof value !== "number") invalid(path, "number")
    return value
  }
  if (codec === "bigint") {
    if (typeof value !== "bigint") invalid(path, "bigint")
    return value
  }
  if (codec === "decimal") {
    if (direction === "encode") {
      try {
        return formatDecimal(value as Decimal)
      } catch {
        invalid(path, "Decimal")
      }
    }
    if (typeof value !== "string") invalid(path, "Decimal string")
    const parsed = parseDecimal(value)
    if (parsed.tag === "Left") invalid(path, "Decimal string")
    return parsed.value
  }
  if (codec === "bytes") {
    if (!(value instanceof Uint8Array)) invalid(path, "Uint8Array")
    return new Uint8Array(value)
  }
  if (codec === "js-object") {
    if (
      (typeof value !== "object" && typeof value !== "function") ||
      value === null
    ) {
      invalid(path, "host object")
    }
    return value
  }
  if (codec === "js-number") {
    if (typeof value !== "number") invalid(path, "number")
    return value
  }
  if (codec === "js-string") {
    if (typeof value !== "string") invalid(path, "string")
    return value
  }
  if (codec === "js-null") {
    if (value !== null) invalid(path, "null")
    return value
  }
  if (codec === "js-undefined") {
    if (value !== undefined) invalid(path, "undefined")
    return value
  }
  if ("nullOr" in codec) {
    return value === null
      ? null
      : convertValue(value, codec.nullOr, path, direction, scope)
  }
  if ("undefinedOr" in codec) {
    return value === undefined
      ? undefined
      : convertValue(value, codec.undefinedOr, path, direction, scope)
  }
  if ("nullable" in codec) {
    return value === null || value === undefined
      ? value
      : convertValue(value, codec.nullable, path, direction, scope)
  }
  if ("promise" in codec) {
    if (!isPromiseLike(value)) invalid(path, "PromiseLike")
    return value
  }
  if ("rawCallback" in codec) {
    if (typeof value !== "function") invalid(path, "function")
    return value
  }
  if ("array" in codec) {
    if (!Array.isArray(value)) invalid(path, "array")
    // `Array.from` visits the holes of a sparse array too, as `undefined`.
    return Array.from(value, (item, index) =>
      convertValue(item, codec.array, `${path}[${index}]`, direction, scope)
    )
  }
  if ("mutableArray" in codec) {
    if (!Array.isArray(value)) invalid(path, "mutable array")
    Array.from(value, (item, index) => {
      convertValue(
        item,
        codec.mutableArray,
        `${path}[${index}]`,
        direction,
        scope
      )
    })
    return value
  }
  if ("tuple" in codec) {
    if (!Array.isArray(value) || value.length !== codec.tuple.length) {
      invalid(path, `tuple of length ${codec.tuple.length}`)
    }
    return codec.tuple.map((itemCodec, index) =>
      convertValue(
        value[index],
        itemCodec,
        `${path}[${index}]`,
        direction,
        scope
      )
    )
  }
  if ("callback" in codec) {
    if (typeof value !== "function") invalid(path, "function")
    if (direction === "encode") {
      const lifetime = codec.callback.lifetime ?? "during-call"
      const invocation = codec.callback.invocation ?? "sync"
      const parameter = codec.callback.parameter ?? path
      let released = false
      scope?.register(lifetime, () => {
        released = true
      })
      return (...arguments_: ReadonlyArray<unknown>) => {
        if (released) {
          const error = new CallbackReleasedError(
            scope?.symbol ?? "foreign",
            parameter,
            lifetime
          )
          notifyCallbackReleased(error)
          if (invocation === "promise") {
            return Promise.reject(error)
          }
          throw error
        }
        // JavaScript hosts often pass more arguments than the callback takes,
        // as `Array.prototype.map` does. Drop the extra ones; fewer is still
        // a defect.
        const expected = codec.callback.parameters.length
        if (arguments_.length < expected) {
          throw new BoundaryError(
            `${path} was called with ${arguments_.length} argument(s), expected ${expected}`
          )
        }
        const decoded = encodeArguments(
          arguments_.slice(0, expected),
          codec.callback.parameters
        )
        let result: unknown = value
        for (const argument of decoded) {
          if (typeof result !== "function") invalid(path, "curried function")
          result = Reflect.apply(result, undefined, [argument])
        }
        if (isPromiseLike(result) && !isPromiseCodec(codec.callback.result)) {
          throw new BoundaryError(`${path} returned PromiseLike`)
        }
        return decodeValue(result, codec.callback.result, `${path} result`)
      }
    }
    const host = value
    const apply = (arguments_: ReadonlyArray<unknown>): unknown =>
      arguments_.length === codec.callback.parameters.length
        ? decodeValue(
            Reflect.apply(
              host,
              undefined,
              encodeArguments(arguments_, codec.callback.parameters)
            ),
            codec.callback.result,
            `${path} result`
          )
        : (argument: unknown) => apply([...arguments_, argument])
    return apply([])
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    invalid(path, "record")
  }
  const source = value as Record<string, unknown>
  const copy: Record<string, unknown> = {}
  for (const [key, fieldSpec] of Object.entries(codec.record)) {
    const optional =
      typeof fieldSpec === "object" &&
      fieldSpec !== null &&
      "optional" in fieldSpec
    const fieldCodec = optional ? fieldSpec.optional : fieldSpec
    if (!Object.hasOwn(source, key)) {
      if (optional) continue
      invalid(`${path}.${key}`, "present field")
    }
    Object.defineProperty(copy, key, {
      enumerable: true,
      value: convertValue(
        source[key],
        fieldCodec,
        `${path}.${key}`,
        direction,
        scope
      ),
    })
  }
  return Object.freeze(copy)
}

function isPromiseCodec(codec: ForeignCodec): boolean {
  return typeof codec === "object" && "promise" in codec
}

function invalid(path: string, expected: string): never {
  throw new BoundaryError(`${path} must be ${expected}`)
}

function isPromiseLike(value: unknown): value is PromiseLike<unknown> {
  return (
    (typeof value === "object" || typeof value === "function") &&
    value !== null &&
    typeof (value as { then?: unknown }).then === "function"
  )
}
