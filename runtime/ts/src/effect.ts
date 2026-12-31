import { defectWithSuppressed } from "./cleanup-defect"
import { createDuration, type Duration } from "./clock-value"
import type { Iterable, RuntimeDictionary } from "./collection"
import { locateRuntimeDefect, type RuntimeSource } from "./runtime-diagnostic"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

export type Unit = undefined

export type Effect<Environment, Failure, Success> = ((
  environment: Environment,
  context?: EffectContext
) => Promise<Success> | Success) & {
  readonly __failure?: Failure
}

export type EffectCancellationCleanup = () => void | Promise<void>
export type EffectResourceFinalizer = () => void | Promise<void>

export type EffectResourceRegistration = Readonly<{
  readonly ready: Promise<void>
  readonly unregister: () => void
}>

/**
 * Runner-owned lifecycle state shared by every operation in one Effect run.
 *
 * It is deliberately separate from Seseragi's typed failure channel. A
 * cancelled execution is a host lifecycle event, not a value user code can
 * catch with `mapError`.
 */
export type EffectContext = Readonly<{
  readonly signal: AbortSignal
  readonly cancelled: boolean
  readonly onCancel: (cleanup: EffectCancellationCleanup) => () => void
}>

export type EffectExecution = Readonly<{
  readonly context: EffectContext
  readonly cancel: () => Promise<void>
  readonly close: () => Promise<void>
}>

const effectContext = Symbol("seseragi.effect-context")

type ResourceFinalizerEntry = {
  active: boolean
  readonly finalizer: EffectResourceFinalizer
  // When it was registered, so a scope that takes entries over from another
  // still releases them in reverse order of acquisition.
  readonly order: number
}

let finalizerOrder = 0

// `handOverExecution` reads the entries, acquisitions and state too.
//
// A scope closes in the same order however its body ended: what the body was
// still inside of, from the inside out; the Fibers it started; its resources.
class ResourceScope {
  readonly finalizers: ResourceFinalizerEntry[] = []
  readonly children = new Set<ResourceFinalizerEntry>()
  // The body leaves these by itself unless a cancellation stops it, and then
  // the scope runs them: the end of `ensuring`, `bracket`, an inner `scoped`
  // and the branches of `race` or `parallel`.
  private readonly bodyExits: ResourceFinalizerEntry[] = []
  readonly acquisitions = new Set<Promise<void>>()
  state: "open" | "closing" | "closed" = "open"
  // The scope that took over what this one held; see `handOverExecution`.
  owner: ResourceScope | undefined
  private closing: Promise<void> | undefined

  register(finalizer: EffectResourceFinalizer): EffectResourceRegistration {
    if (this.owner !== undefined) return this.owner.register(finalizer)
    return this.add(finalizer, (entry) => this.finalizers.push(entry))
  }

  /** Registers the cancellation of a Fiber that the body started. */
  registerChild(
    interrupt: EffectResourceFinalizer
  ): EffectResourceRegistration {
    if (this.owner !== undefined) return this.owner.registerChild(interrupt)
    return this.add(interrupt, (entry) => this.children.add(entry))
  }

  /** Registers what the body does when it leaves an Effect it is inside of. */
  registerBodyExit(exit: EffectResourceFinalizer): EffectResourceRegistration {
    if (this.owner !== undefined) return this.owner.registerBodyExit(exit)
    return this.add(exit, (entry) => this.bodyExits.push(entry))
  }

  private add(
    finalizer: EffectResourceFinalizer,
    insert: (entry: ResourceFinalizerEntry) => void
  ): EffectResourceRegistration {
    if (this.state === "closed") {
      return Object.freeze({
        ready: runResourceFinalizer(finalizer),
        unregister: () => undefined,
      })
    }
    const entry: ResourceFinalizerEntry = {
      active: true,
      finalizer,
      order: finalizerOrder++,
    }
    insert(entry)
    return Object.freeze({
      ready: Promise.resolve(),
      unregister: () => {
        entry.active = false
        // A long-lived scope must not keep every Fiber it ever started.
        ;(this.owner ?? this).children.delete(entry)
        while (this.bodyExits.at(-1)?.active === false) this.bodyExits.pop()
      },
    })
  }

  close(): Promise<void> {
    if (this.owner !== undefined) return Promise.resolve()
    if (this.closing !== undefined) return this.closing
    this.state = "closing"
    this.closing = this.drain()
    return this.closing
  }

  async acquire<Resource>(
    action: () => Resource | Promise<Resource>
  ): Promise<Resource> {
    if (this.owner !== undefined) return this.owner.acquire(action)
    let completed = (): void => undefined
    const pending = new Promise<void>((resolve) => {
      completed = resolve
    })
    // Register before calling the host: it may request cancellation
    // synchronously, or finish after this scope starts closing.
    this.acquisitions.add(pending)
    try {
      return await action()
    } finally {
      this.acquisitions.delete(pending)
      completed()
    }
  }

  private async drain(): Promise<void> {
    const defects: unknown[] = []
    while (
      this.bodyExits.length > 0 ||
      this.children.size > 0 ||
      this.finalizers.length > 0 ||
      this.acquisitions.size > 0
    ) {
      // A late acquisition must install its finalizer before this scope
      // releases older resources or announces completion.
      if (this.acquisitions.size > 0) {
        await Promise.all([...this.acquisitions])
        continue
      }
      if (this.bodyExits.length === 0 && this.children.size > 0) {
        // Every Fiber is asked before any is waited for, because the cleanup
        // of one may wait for the end of another.
        const children = [...this.children].filter((child) => child.active)
        this.children.clear()
        const interrupted = children.map(async (child) => {
          child.active = false
          await child.finalizer()
        })
        for (const result of await Promise.allSettled(interrupted)) {
          if (result.status === "rejected") {
            defects.push(normalizeFinalizerDefect(result.reason))
          }
        }
        continue
      }
      const entry = this.bodyExits.pop() ?? this.finalizers.pop()
      if (entry === undefined || !entry.active) continue
      entry.active = false
      try {
        await entry.finalizer()
      } catch (error) {
        defects.push(normalizeFinalizerDefect(error))
      }
    }
    this.state = "closed"
    if (defects.length > 0) throw defectWithSuppressed(defects)
  }
}

const resourceScopes = new WeakMap<EffectContext, ResourceScope>()

function resourceScopeOf(context: EffectContext): ResourceScope {
  const existing = resourceScopes.get(context)
  if (existing !== undefined) return existing
  const scope = new ResourceScope()
  resourceScopes.set(context, scope)
  context.onCancel(() => scope.close())
  return scope
}

function contextWithResourceScope(
  context: EffectContext,
  scope: ResourceScope
): EffectContext {
  const child = Object.freeze({
    signal: context.signal,
    get cancelled() {
      return context.signal.aborted
    },
    onCancel: context.onCancel,
  })
  resourceScopes.set(child, scope)
  return child
}

function maskedContext(
  scope: ResourceScope,
  owner: EffectContext
): EffectContext {
  const controller = new AbortController()
  const context = Object.freeze({
    signal: controller.signal,
    cancelled: false,
    onCancel: (_cleanup: EffectCancellationCleanup) => () => undefined,
  })
  resourceScopes.set(context, scope)
  // The test clock also has to wait for the Fibers that run meanwhile.
  activities.set(context.signal, activityOf(owner))
  shareTurn(owner, context)
  return context
}

// The scheduler turn that a Fiber is in, or ended in. The runtime runs a turn
// as microtasks only, so the numbers just tell apart turns that began at
// different checkpoints.
type Turn = {
  id: number
  /** The Fibers it interrupted and waits for, itself or through a child. */
  readonly interrupting: Set<Turn>
  /** How many cancellations, its own or a child's, await a quiet timer turn. */
  draining: number
  /** The turns, its own or a child's, that let the host take its turn. */
  readonly holding: Set<Turn>
  /** How many times it, or a child, asks whether a Fiber ends in its turn. */
  asking: number
  readonly parent: Turn | undefined
  /** The signal of the execution whose cancellation this turn can put off. */
  readonly owner: AbortSignal
  /** The Fiber started or a wait completed, with no checkpoint since. */
  resumed: boolean
  /** How many releases, which a cancellation does not stop, are running. */
  masked: number
  /** The turn in which the outermost running release began. */
  releasedIn: number
  /** The last releases that passed a checkpoint; see `interruptFiberState`. */
  readonly releases: { readonly began: number; readonly ended: number }[]
  /** Start the cancellations that wait for the next checkpoint, by execution. */
  postponed: Map<AbortSignal, () => void> | undefined
  /** How many Effects ran since the last checkpoint. */
  steps: number
  /** How many Effects may run until the Fiber looks at the host again. */
  untilHostCheck: number
}

let latestTurn = 0
// A Fiber that ran this many Effects without a checkpoint may be cancelled
// where it is (spec 5.11).
const checkpointStepLimit = 10_000
const hostCheckSteps = 1_000
// By the signal that every context of one execution shares.
const turns = new WeakMap<AbortSignal, Turn>()
// Outputs currently being written, by execution, which nothing takes back.
const writingOutputs = new WeakMap<AbortSignal, Set<Promise<void>>>()

function isWriting(signal: AbortSignal): boolean {
  const writes = writingOutputs.get(signal)
  return writes !== undefined && writes.size > 0
}

async function waitForWrites(signal: AbortSignal): Promise<void> {
  for (;;) {
    const writes = writingOutputs.get(signal)
    if (writes === undefined || writes.size === 0) return
    await Promise.all(writes)
  }
}

function turnOf(context: EffectContext): Turn {
  const existing = turns.get(context.signal)
  if (existing !== undefined) return existing
  const turn: Turn = {
    id: latestTurn,
    interrupting: new Set(),
    draining: 0,
    holding: new Set(),
    asking: 0,
    parent: undefined,
    owner: context.signal,
    resumed: false,
    masked: 0,
    releasedIn: 0,
    releases: [],
    postponed: undefined,
    steps: 0,
    untilHostCheck: hostCheckSteps,
  }
  turns.set(context.signal, turn)
  return turn
}

/** Internal: notes that the Fiber resumed from a checkpoint, in a new turn. */
export function passCheckpoint(context: EffectContext): void {
  latestTurn += 1
  const turn = turnOf(context)
  turn.id = latestTurn
  turn.steps = 0
  completeWait(context)
}

/**
 * Internal: notes that a wait of the Fiber completed. A cancellation requested
 * from now on is observed at the next checkpoint, so what the wait delivered
 * is not lost.
 */
export function completeWait(context: EffectContext): void {
  const turn = turnOf(context)
  if (turn.masked === 0) turn.resumed = true
}

/**
 * Internal: the Fiber reached a checkpoint. Call it before the wait or the
 * host operation starts: a cancellation that was put off is observed here.
 */
export function reachCheckpoint(context: EffectContext): void {
  const turn = turnOf(context)
  if (turn.masked === 0) startPostponed(turn, context.signal)
  throwIfCancelled(context)
}

function startPostponed(turn: Turn, signal: AbortSignal): void {
  if (turn.owner === signal) turn.resumed = false
  const start = turn.postponed?.get(signal)
  if (start === undefined) return
  turn.postponed?.delete(signal)
  if (turn.postponed?.size === 0) turn.postponed = undefined
  start()
}

/**
 * Internal: runs an output. A cancellation requested meanwhile is observed at
 * the next checkpoint after it, as on a host that writes at once.
 */
export async function awaitOutput<Value>(
  value: Promise<Value> | Value,
  context: EffectContext
): Promise<Value> {
  const turn = turnOf(context)
  // A release is not cancelled anyway.
  if (turn.masked > 0) return await value
  let written = (): void => undefined
  const writing = new Promise<void>((resolve) => {
    written = resolve
  })
  let writes = writingOutputs.get(context.signal)
  if (writes === undefined) {
    writes = new Set()
    writingOutputs.set(context.signal, writes)
  }
  writes.add(writing)
  try {
    return await value
  } finally {
    writes.delete(writing)
    if (writes.size === 0) writingOutputs.delete(context.signal)
    written()
  }
}

// Every microtask of the Fiber runs before a timer. One that has not ended or
// reached a checkpoint by then waits for the host in a way the runtime does
// not know, which is a checkpoint too. A Fiber that never stops would hold
// back the timer as well, so it is cancelled once it used up the budget.
async function startPostponedWhenQuiet(
  turn: Turn,
  signal: AbortSignal,
  start: () => void
): Promise<void> {
  const started = (): boolean => turn.postponed?.get(signal) !== start
  await waitForWrites(signal)
  let spent = 0
  await settleTurn(() => {
    spent += 1
    return started()
  })
  if (started()) return
  if (spent >= turnBudget && turn.masked === 0)
    return startPostponed(turn, signal)
  const draining = turnAndParents(turn)
  for (const each of draining) each.draining += 1
  await nextTimerTurn()
  for (const each of draining) each.draining -= 1
  // A running release is waited for; see `runMasked`.
  if (!started() && turn.masked === 0) startPostponed(turn, signal)
}

// Runs a release, during which no cancellation is observed.
async function runMasked(
  owner: EffectContext,
  release: () => Promise<Unit> | Unit
): Promise<void> {
  const turn = turnOf(owner)
  if (turn.masked === 0) turn.releasedIn = turn.id
  turn.masked += 1
  try {
    await release()
  } finally {
    unmask(turn)
  }
}

// Fibers get only a few turns ahead of one that waits for a timer of the
// runtime, so more releases than this are not asked about.
const keptReleases = 16

function unmask(turn: Turn): void {
  turn.masked -= 1
  if (turn.masked === 0 && turn.id > turn.releasedIn) {
    turn.releases.push({ began: turn.releasedIn, ended: turn.id })
    if (turn.releases.length > keptReleases) turn.releases.shift()
  }
  if (turn.masked === 0 && turn.postponed !== undefined) {
    for (const [signal, start] of turn.postponed)
      void startPostponedWhenQuiet(turn, signal, start)
  }
}

/**
 * What keeps the test clock of one execution from moving: its Fibers that
 * yielded, and those that wait for the host. Every other Fiber that can run
 * does so in microtasks, so none is left when a timer fires.
 */
type Activity = {
  yielding: number
  hosted: number
  /** Runs when a Fiber that called `yieldNow` is about to go on. */
  yieldEnds: (() => void) | undefined
}
const activities = new WeakMap<AbortSignal, Activity>()

function activityOf(context: EffectContext): Activity {
  const existing = activities.get(context.signal)
  if (existing !== undefined) return existing
  const activity: Activity = { yielding: 0, hosted: 0, yieldEnds: undefined }
  activities.set(context.signal, activity)
  return activity
}

/** Internal: waits for the host, during which the test clock stands still. */
export async function awaitHost<Value>(
  value: Promise<Value> | Value,
  context: EffectContext
): Promise<Value> {
  const activity = activityOf(context)
  activity.hosted += 1
  try {
    return await value
  } finally {
    activity.hosted -= 1
  }
}

/** Internal: calls `action` whenever a Fiber resumes from `yieldNow`. */
export function onYieldEnd(context: EffectContext, action: () => void): void {
  activityOf(context).yieldEnds = action
}

/** Internal: whether a Fiber of the execution waits for the host. */
export function awaitsHost(context: EffectContext): boolean {
  return activityOf(context).hosted > 0
}

// Timers of the runtime itself. The work after them belongs to a turn that
// began before they were set.
let internalTimers = 0
// Those of them that wait for a cancellation or a cleanup to end.
let quietTimers = 0

// A Fiber that gives way goes on after the microtasks of the others. Timers wait
// at least a millisecond, which adds up when many Fibers take turns.
const nextMacrotask: (action: () => void) => void =
  typeof setImmediate === "function"
    ? (action) => void setImmediate(action)
    : (action) => void setTimeout(action, 0)

// The end of a cancellation is no checkpoint, but the runtime waits for a timer
// to see it. A Fiber that called `yieldNow` waits until then, or it would get
// ahead of the one that cancels. Fibers that cancel without end do not hold it
// back for ever.
const mostHolds = 64

/** Internal: whether a timer of the runtime itself is still pending. */
export function hasInternalTimer(): boolean {
  return internalTimers > 0
}

function nextTimerTurn(): Promise<void> {
  internalTimers += 1
  quietTimers += 1
  return new Promise((resolve) =>
    nextMacrotask(() => {
      internalTimers -= 1
      quietTimers -= 1
      resolve()
    })
  )
}

/**
 * Internal: resolves when no Fiber of the execution can go on before a sleep
 * on the test clock ends, or when no Fiber sleeps any more.
 */
export async function awaitIdle(
  context: EffectContext,
  sleeping: () => boolean
): Promise<void> {
  const activity = activityOf(context)
  for (let quiet = 0; quiet < 2 && sleeping(); ) {
    await new Promise<void>((resolve) =>
      setTimeout(resolve, activity.hosted > 0 ? 1 : 0)
    )
    const busy =
      activity.yielding > 0 || activity.hosted > 0 || internalTimers > 0
    quiet = busy ? 0 : quiet + 1
  }
}

/** Internal: a Fiber's work in `child` stays in the turn of `parent`. */
export function shareTurn(parent: EffectContext, child: EffectContext): void {
  turns.set(child.signal, turnOf(parent))
}

/** Internal: a branch of a Fiber's work keeps a turn of its own. */
export function forkTurn(parent: EffectContext, child: EffectContext): void {
  turns.set(child.signal, startedTurn(turnOf(parent), child))
}

// The turn of work that starts in `parent`.
function startedTurn(parent: Turn, context: EffectContext): Turn {
  return {
    id: parent.id,
    interrupting: new Set(),
    draining: 0,
    holding: new Set(),
    asking: 0,
    parent,
    owner: context.signal,
    // Work that starts runs to its first checkpoint, as after a wait.
    resumed: true,
    masked: 0,
    releasedIn: 0,
    releases: [],
    postponed: undefined,
    steps: 0,
    untilHostCheck: hostCheckSteps,
  }
}

// An operation that the host ends at once resumes its Fiber in a microtask.
// Timers and signals run only between macrotasks, so a Fiber that repeats such
// operations would hold back every sleep and Ctrl-C.
const hostTurnLimit = 10
let awaitedHostTurn:
  | {
      readonly since: number
      readonly arrived: Promise<void>
    }
  | undefined

/**
 * Internal: the next turn of the host when Fibers have held it back for too
 * long. Every Fiber that waits for it resumes in the order it asked.
 */
export function overdueHostTurn(): Promise<void> | undefined {
  if (awaitedHostTurn === undefined) {
    awaitedHostTurn = {
      since: performance.now(),
      arrived: new Promise<void>((resolve) =>
        setTimeout(() => {
          awaitedHostTurn = undefined
          resolve()
        }, 0)
      ),
    }
    return undefined
  }
  return performance.now() - awaitedHostTurn.since < hostTurnLimit
    ? undefined
    : awaitedHostTurn.arrived
}

// Counts an Effect that the Fiber is about to run. A Fiber that keeps running
// without waiting for the host lets the host take its turn now and then.
function countFiberStep(context: EffectContext): Promise<void> | undefined {
  const turn = turnOf(context)
  turn.steps += 1
  turn.untilHostCheck -= 1
  if (turn.untilHostCheck > 0) return undefined
  turn.untilHostCheck = hostCheckSteps
  // How long a Fiber runs before it can be cancelled depends on its own steps
  // only, never on the speed of the host or on what ran before it.
  const arrived = overdueHostTurn()
  if (arrived === undefined) return undefined
  return awaitBetweenSteps(arrived, context, turn.steps >= checkpointStepLimit)
}

async function awaitBetweenSteps(
  arrived: Promise<void>,
  context: EffectContext,
  cancellable: boolean
): Promise<void> {
  // The Fiber can go on, so a test does not time out meanwhile.
  internalTimers += 1
  try {
    await (cancellable ? arrived : awaitUnobserved(arrived, turnOf(context)))
  } finally {
    internalTimers -= 1
  }
  if (cancellable) throwIfCancelled(context)
}

// This wait is no checkpoint: what the Fiber does next still belongs to the
// same turn. So neither a cancellation nor a race may observe the wait.
async function awaitUnobserved(
  arrived: Promise<void>,
  turn: Turn
): Promise<void> {
  const holders = turnAndParents(turn)
  for (const each of holders) each.holding.add(turn)
  turn.masked += 1
  try {
    await arrived
  } finally {
    for (const each of holders) each.holding.delete(turn)
    unmask(turn)
  }
}

/**
 * Internal: waits for the turn of the host before an operation starts. A
 * cancellation that arrives meanwhile keeps the operation from starting.
 */
export async function awaitHostTurn(
  turn: Promise<void>,
  context: EffectContext
): Promise<void> {
  const activity = activityOf(context)
  activity.yielding += 1
  try {
    await turn
  } finally {
    activity.yielding -= 1
  }
  reachCheckpoint(context)
}

/**
 * Internal: `passCheckpoint` for a wait that can end without the host. Await
 * the result when there is one, so that such waits do not hold back the host.
 * No cancellation is observed meanwhile, so what the wait delivered is kept.
 */
export function passWait(context: EffectContext): Promise<void> | undefined {
  passCheckpoint(context)
  const arrived = overdueHostTurn()
  if (arrived === undefined) return undefined
  const activity = activityOf(context)
  activity.yielding += 1
  return awaitUnobserved(arrived, turnOf(context)).finally(() => {
    activity.yielding -= 1
  })
}

/** Internal: the turn that the Fiber is in; a lower number is earlier. */
export function currentTurn(context: EffectContext): number {
  return turnOf(context).id
}

/** Internal: enters the turn that something the Fiber took arrived in. */
export function enterTurn(context: EffectContext, id: number): void {
  const turn = turnOf(context)
  if (id <= turn.id) return
  turn.id = id
  turn.steps = 0
}

function turnAndParents(turn: Turn): readonly Turn[] {
  const found = [turn]
  for (let next = turn.parent; next !== undefined; next = next.parent) {
    found.push(next)
  }
  return found
}

// Whether a cancellation that the Fiber waits for is only awaiting its quiet
// timer turn, or work no later than `limit` only lets the host take its turn.
// A cleanup that sleeps or waits for the host is neither.
function awaitsDrain(
  turn: Turn,
  limit: number,
  seen = new Set<Turn>()
): boolean {
  if (turn.draining > 0) return true
  for (const held of turn.holding) if (held.id <= limit) return true
  seen.add(turn)
  for (const interrupted of turn.interrupting) {
    if (!seen.has(interrupted) && awaitsDrain(interrupted, limit, seen))
      return true
  }
  return false
}

// Whether a Fiber in `turn` is no later than one that ended in `limit`.
function turnWithin(turn: Turn, limit: number): boolean {
  return turn.id <= limit
}

/** Registers cleanup in the current lexical Effect resource scope. */
export function registerResourceFinalizer(
  context: EffectContext,
  finalizer: EffectResourceFinalizer
): EffectResourceRegistration {
  return resourceScopeOf(context).register(finalizer)
}

// How many acquisitions each execution is running, in any of its scopes, by
// the signal they share; see `executionAcquiring`.
const acquiring = new WeakMap<AbortSignal, number>()

/** Supervises host acquisition through its atomic resource handoff. */
export function withResourceAcquisition<Resource>(
  context: EffectContext,
  action: () => Resource | Promise<Resource>
): Promise<Resource> {
  throwIfCancelled(context)
  const { signal } = context
  acquiring.set(signal, (acquiring.get(signal) ?? 0) + 1)
  const acquired = (): void => {
    acquiring.set(signal, (acquiring.get(signal) ?? 1) - 1)
  }
  const acquisition = resourceScopeOf(context).acquire(action)
  void acquisition.then(acquired, acquired)
  return acquisition
}

/** Attaches the shared lifecycle context to a host-owned environment record. */
export function attachEffectContext<Environment extends object>(
  environment: Environment,
  context: EffectContext
): Environment {
  Object.defineProperty(environment, effectContext, {
    configurable: false,
    enumerable: false,
    value: context,
    writable: false,
  })
  return environment
}

/** Retrieves the lifecycle context supplied to a host-owned environment. */
export function effectContextOf(
  environment: unknown
): EffectContext | undefined {
  if (typeof environment !== "object" || environment === null) {
    return undefined
  }
  return (environment as { readonly [effectContext]?: EffectContext })[
    effectContext
  ]
}

// Sets how many callers an error records and returns the number before. A host
// that froze its globals keeps its own number.
function limitStack(limit: number): number {
  const before = Error.stackTraceLimit
  Reflect.set(Error, "stackTraceLimit", limit)
  return before
}

/**
 * A runner-level cancellation signal; never a Seseragi typed failure. Nothing
 * shows where it was made, and recording that place takes much of the time of a
 * cancellation, so the stack is left out.
 */
export class EffectCancellation extends Error {
  constructor() {
    const limit = limitStack(0)
    super("effect execution cancelled")
    limitStack(limit)
    this.name = "EffectCancellation"
  }
}

// The reason that `abort` makes by itself, which foreign code may see.
function abortReason(): unknown {
  const limit = limitStack(0)
  try {
    return AbortSignal.abort().reason
  } finally {
    limitStack(limit)
  }
}

export function isEffectCancellation(
  error: unknown
): error is EffectCancellation {
  return error instanceof EffectCancellation
}

export function throwIfCancelled(context: EffectContext): void {
  if (context.signal.aborted) {
    throw new EffectCancellation()
  }
}

/**
 * Creates an isolated cancellation scope for exactly one root Effect run.
 * Cleanup registered after abort joins the same drain while cancellation is
 * settling, including cleanup registered by another cleanup. The drain closes
 * only after one quiet event-loop turn with no tracked work.
 * Cleanup failures are intentionally absorbed: cancellation must not surface
 * as a stale host exception after the owning UI has moved on. A stream that
 * stops one of its pulls passes `reportCleanupFailures`, so `cancel` rejects
 * with them: its consumer is still waiting for the stream to close.
 */
export function createEffectExecution(
  parentContext?: EffectContext,
  reportCleanupFailures = false,
  // A Fiber that `fork` started ends with the scope that owns it instead.
  cancelWithParent = true
): EffectExecution {
  const controller = new AbortController()
  if (parentContext !== undefined) {
    activities.set(controller.signal, activityOf(parentContext))
  }
  const rootScope = new ResourceScope()
  const cleanups = new Set<EffectCancellationCleanup>()
  const started = new Set<EffectCancellationCleanup>()
  const pending = new Set<Promise<void>>()
  const failures: unknown[] | undefined = reportCleanupFailures ? [] : undefined
  let cancellation: Promise<void> | undefined
  let start = (): void => undefined
  let settlePostponed: ((closing: Promise<void>) => void) | undefined
  let cleanupEpoch = 0
  const startCleanup = (cleanup: EffectCancellationCleanup): void => {
    if (started.has(cleanup)) return
    started.add(cleanup)
    cleanupEpoch += 1
    cleanups.delete(cleanup)
    const task = runCancellationCleanup(cleanup, failures)
    pending.add(task)
    void task.then(() => pending.delete(task))
  }
  const drainCleanups = async (): Promise<void> => {
    while (true) {
      for (const cleanup of [...cleanups]) startCleanup(cleanup)
      const snapshot = [...pending]
      if (snapshot.length > 0) {
        await Promise.all(snapshot)
        continue
      }
      const quietEpoch = cleanupEpoch
      const draining = turnAndParents(turnOf(context))
      for (const turn of draining) turn.draining += 1
      await nextTimerTurn()
      for (const turn of draining) turn.draining -= 1
      if (
        cleanups.size === 0 &&
        pending.size === 0 &&
        cleanupEpoch === quietEpoch
      ) {
        return
      }
    }
  }
  const context: EffectContext = Object.freeze({
    signal: controller.signal,
    get cancelled() {
      return controller.signal.aborted
    },
    onCancel(cleanup) {
      if (started.has(cleanup)) return () => undefined
      if (controller.signal.aborted) {
        startCleanup(cleanup)
        return () => undefined
      }
      cleanups.add(cleanup)
      return () => {
        cleanups.delete(cleanup)
      }
    },
  })
  resourceScopes.set(context, rootScope)
  if (parentContext !== undefined) shareTurn(parentContext, context)
  executionCleanups.set(context, cleanups)
  let detachParent = (): void => undefined
  const execution = Object.freeze({
    context,
    cancel() {
      if (cancellation !== undefined) return cancellation
      const turn = turnOf(context)
      // Another execution of the same Fiber, such as a pull that a stream
      // stops, is cancelled at once unless it is writing.
      const postpone =
        isWriting(controller.signal) ||
        (turn.resumed && turn.owner === controller.signal)
      let resolveCancellation = (): void => undefined
      let rejectCancellation = (_error: unknown): void => undefined
      cancellation = new Promise<void>((resolve, reject) => {
        resolveCancellation = resolve
        rejectCancellation = reject
      })
      start = (): void => {
        settlePostponed = undefined
        detachParent()
        controller.abort(abortReason())
        for (const cleanup of [...cleanups]) startCleanup(cleanup)
        void (async () => {
          await drainCleanups()
          if (failures === undefined) return await rootScope.close()
          await rootScope.close().catch((error: unknown) => {
            failures.push(error)
          })
          if (failures.length > 0) throw defectWithSuppressed(failures)
        })().then(resolveCancellation, rejectCancellation)
      }
      if (postpone) {
        // The work may also end first, and is then not cancelled at all.
        settlePostponed = (closing) => {
          closing.then(resolveCancellation, rejectCancellation)
        }
        turn.postponed ??= new Map()
        turn.postponed.set(controller.signal, start)
        void startPostponedWhenQuiet(turn, controller.signal, start)
      } else start()
      return cancellation
    },
    close() {
      detachParent()
      const closing = rootScope.close()
      const turn = turnOf(context)
      if (turn.owner === controller.signal) turn.resumed = false
      if (turn.postponed?.get(controller.signal) === start) {
        turn.postponed.delete(controller.signal)
        if (turn.postponed.size === 0) turn.postponed = undefined
      }
      settlePostponed?.(closing)
      settlePostponed = undefined
      return closing
    },
  })
  if (parentContext !== undefined && cancelWithParent) {
    detachParent = parentContext.onCancel(() => execution.cancel())
  }
  return execution
}

// The unstarted cleanups of each execution, by its context.
const executionCleanups = new WeakMap<
  EffectContext,
  ReadonlySet<EffectCancellationCleanup>
>()

/**
 * Internal: hands what an execution that has finished its work holds over
 * to `owner`, which releases it when it closes, and closes the execution.
 * Its resources move to the owner's scope, which also takes what is later
 * registered in its own, as by a finalizer that acquires. One with a cleanup
 * or an acquisition still registered is kept whole until the owner closes.
 * It returns false when the execution holds nothing, and leaves it to the
 * caller. It lives outside `createEffectExecution`, so a program without
 * streams does not carry it.
 */
export function handOverExecution(
  execution: EffectExecution,
  owner: EffectContext
): boolean {
  const scope = resourceScopes.get(execution.context)
  if (scope === undefined || scope.state !== "open") return false
  const finalizers = scope.finalizers
  // A finished `scoped` leaves an inactive entry behind.
  while (finalizers.at(-1)?.active === false) finalizers.pop()
  const busy =
    scope.acquisitions.size > 0 ||
    (executionCleanups.get(execution.context)?.size ?? 0) > 0
  const children = scope.children
  if (!busy && finalizers.length === 0 && children.size === 0) return false
  const ownerScope = resourceScopeOf(owner)
  if (busy || ownerScope.state !== "open") {
    // Kept whole, it is released where its oldest resource would be.
    const first = finalizers.find((entry) => entry.active)
    if (ownerScope.state === "closed" || first === undefined) {
      registerResourceFinalizer(owner, () => execution.close())
    } else {
      insertInOrder(ownerScope.finalizers, {
        active: true,
        finalizer: () => execution.close(),
        order: first.order,
      })
    }
    return true
  }
  // The same entries move, so their registrations can still unregister them.
  for (const entry of finalizers.splice(0)) {
    if (entry.active) insertInOrder(ownerScope.finalizers, entry)
  }
  for (const child of children) ownerScope.children.add(child)
  children.clear()
  scope.owner = ownerScope
  void execution.close()
  return true
}

function insertInOrder(
  finalizers: ResourceFinalizerEntry[],
  entry: ResourceFinalizerEntry
): void {
  let index = finalizers.length
  while (index > 0 && (finalizers[index - 1]?.order ?? 0) > entry.order) {
    index -= 1
  }
  finalizers.splice(index, 0, entry)
}

/** Internal: whether an execution is still acquiring a resource. */
export function executionAcquiring(execution: EffectExecution): boolean {
  return (acquiring.get(execution.context.signal) ?? 0) > 0
}

export type EffectFailure<Failure> = {
  readonly kind: "failure"
  readonly error: Failure
}

export type EffectSuccess<Success> = {
  readonly kind: "success"
  readonly value: Success
}

export type EffectResult<Failure, Success> =
  | EffectFailure<Failure>
  | EffectSuccess<Success>

class TypedFailureSignal<Failure> {
  readonly error: Failure

  constructor(error: Failure) {
    this.error = error
  }
}

export function isTypedFailureSignal(error: unknown): boolean {
  return error instanceof TypedFailureSignal
}

/**
 * Internal: registers what the body of `context` still has to do when a
 * cancellation stops it, so that the cancellation waits for it and reports
 * its defects.
 */
export function registerBodyExit(
  context: EffectContext,
  exit: EffectResourceFinalizer
): EffectResourceRegistration {
  return resourceScopeOf(context).registerBodyExit(exit)
}

async function runResourceFinalizer(
  finalizer: EffectResourceFinalizer
): Promise<void> {
  try {
    await finalizer()
  } catch (error) {
    throw normalizeFinalizerDefect(error)
  }
}

function normalizeFinalizerDefect(error: unknown): unknown {
  if (error instanceof TypedFailureSignal) {
    return new TypeError("Effect finalizer produced a typed failure", {
      cause: error.error,
    })
  }
  return error
}

export const unit: Unit = undefined

export function succeed<Success>(
  value: Success
): Effect<unknown, never, Success> {
  return () => value
}

export function defer<Environment, Failure, Success>(
  thunk: (unit: Unit) => Effect<Environment, Failure, Success>
): Effect<Environment, Failure, Success> {
  return planned({ thunk: thunk as (unit: Unit) => ErasedEffect })
}

// Effect plans are internal and owned by their callable Effect value.
// Interpret binds, deferred construction, and pure combinators in one loop.
// Neither association nor engine-specific tail calls may determine stack
// safety, and pure combinators must not add extra scheduler turns.
type ErasedEffect = Effect<unknown, unknown, unknown>
type StepPlan = {
  readonly source: ErasedEffect
  /** Receives the value of `source`. Without it, a success passes by. */
  readonly onSuccess?: (value: never) => unknown
  /** Receives the typed failure of `source`. Without it, a failure passes by. */
  readonly onFailure?: (error: never) => unknown
  /** What the handler returns: the next Effect, or this step's own result. */
  readonly returns: "effect" | "success" | "failure"
}
type EffectPlan =
  | StepPlan
  | { readonly thunk: (unit: Unit) => ErasedEffect }
  | { readonly at: RuntimeSource; readonly source: ErasedEffect }
/** A step whose source runs, with the position to report for its handler. */
type Continuation = readonly [StepPlan, RuntimeSource | undefined]
const effectPlan = Symbol("seseragi.effect-plan")
type PlannedEffect = ErasedEffect & { readonly [effectPlan]?: EffectPlan }

function planned<Environment, Failure, Success>(
  plan: EffectPlan
): Effect<Environment, Failure, Success> {
  const effect: Effect<Environment, Failure, Success> = (
    environment,
    context
  ) =>
    interpretPlans(
      effect as ErasedEffect,
      environment,
      context ?? createEffectExecution().context
    ) as Promise<Success>
  Object.defineProperty(effect, effectPlan, { value: plan })
  return effect
}

export function atSource<Value>(
  source: RuntimeSource,
  action: () => Value,
  effect: boolean
): Value {
  try {
    const value = action()
    if (!effect || typeof value !== "function") return value
    const plan = (value as PlannedEffect)[effectPlan]
    if (plan !== undefined && "at" in plan) return value
    return planned({ at: source, source: value as ErasedEffect }) as Value
  } catch (error) {
    throw locateEffectDefect(error, source)
  }
}

/** The Defect of a top-level value that is read before its initializer ran. */
export function uninitialized(name: string, source?: RuntimeSource): never {
  throw locateRuntimeDefect(
    new ReferenceError(`\`${name}\` is read before it is initialized`),
    source
  )
}

function locateEffectDefect(
  error: unknown,
  source: RuntimeSource | undefined
): unknown {
  return error instanceof TypedFailureSignal || isEffectCancellation(error)
    ? error
    : locateRuntimeDefect(error, source)
}

async function interpretPlans(
  initial: ErasedEffect,
  environment: unknown,
  context: EffectContext
): Promise<unknown> {
  const continuations: Continuation[] = []
  let current = initial as PlannedEffect
  let source: RuntimeSource | undefined
  try {
    while (true) {
      while (true) {
        const plan = current[effectPlan]
        if (plan === undefined) break
        if ("thunk" in plan) {
          current = plan.thunk(unit)
        } else {
          if ("at" in plan) source = plan.at
          else continuations.push([plan, source])
          current = plan.source
        }
      }
      // `result` is the value after a success, or what was thrown.
      let ok = true
      let result: unknown
      const hostTurn = countFiberStep(context)
      if (hostTurn !== undefined) await hostTurn
      try {
        result = current(environment, context)
      } catch (error) {
        result = Promise.reject(error)
      }
      try {
        result = await awaitWithCancellation(result, context)
      } catch (error) {
        ok = false
        result = error
      }
      while (true) {
        // A defect or a cancellation ends the whole plan.
        const continuation: Continuation | undefined =
          ok || result instanceof TypedFailureSignal
            ? continuations.pop()
            : undefined
        if (continuation === undefined) {
          if (ok) return result
          throw result
        }
        const [step, stepSource]: Continuation = continuation
        const handler = ok ? step.onSuccess : step.onFailure
        if (handler === undefined) continue
        throwIfCancelled(context)
        source = stepSource
        const returned = handler(
          (ok ? result : (result as TypedFailureSignal<unknown>).error) as never
        )
        if (step.returns === "effect") {
          current = returned as PlannedEffect
          break
        }
        ok = step.returns === "success"
        result = ok ? returned : new TypedFailureSignal(returned)
      }
    }
  } catch (error) {
    throw locateEffectDefect(error, source)
  }
}

export function flatMap<
  Environment,
  Failure,
  Success,
  NextEnvironment,
  NextFailure,
  NextSuccess,
>(
  effect: Effect<Environment, Failure, Success>,
  next: (value: Success) => Effect<NextEnvironment, NextFailure, NextSuccess>
): Effect<Environment & NextEnvironment, Failure | NextFailure, NextSuccess> {
  return planned({
    source: effect as ErasedEffect,
    onSuccess: next,
    returns: "effect",
  })
}

export const effectFunctor = /* @__PURE__ */ Object.freeze({
  map:
    <Value, Result>(f: (value: Value) => Result) =>
    <Environment, Failure>(
      effect: Effect<Environment, Failure, Value>
    ): Effect<Environment, Failure, Result> =>
      planned({
        source: effect as ErasedEffect,
        onSuccess: f,
        returns: "success",
      }),
})

export const effectApplicative = /* @__PURE__ */ (() =>
  Object.freeze({
    ...effectFunctor,
    pure: succeed,
    apply:
      <Environment, Failure, Value, Result>(
        functions: Effect<Environment, Failure, (value: Value) => Result>
      ) =>
      (
        values: Effect<Environment, Failure, Value>
      ): Effect<Environment, Failure, Result> =>
        flatMap(functions, (f) => effectFunctor.map(f)(values)),
  }))()

export const effectMonad = /* @__PURE__ */ (() =>
  Object.freeze({
    ...effectApplicative,
    flatMap:
      <Value, NextEnvironment, NextFailure, Result>(
        f: (value: Value) => Effect<NextEnvironment, NextFailure, Result>
      ) =>
      <Environment, Failure>(effect: Effect<Environment, Failure, Value>) =>
        flatMap(effect, f),
  }))()

export function fail<Failure>(error: Failure): Effect<unknown, Failure, never> {
  return () => {
    throw new TypedFailureSignal(error)
  }
}

export function die(message: string): Effect<unknown, never, never> {
  return () => {
    throw new Error(message)
  }
}

type EitherFailure<Value> = Value extends Left<infer Failure> ? Failure : never

type EitherSuccess<Value> = Value extends Right<infer Success> ? Success : never

export function fromEither<Value extends Either<unknown, unknown>>(
  value: Value
): Effect<unknown, EitherFailure<Value>, EitherSuccess<Value>>
export function fromEither(
  value: Either<unknown, unknown>
): Effect<unknown, unknown, unknown> {
  if (value.tag === "Right") {
    const success = value.value
    return succeed(success)
  }
  const failure = value.value
  return fail(failure)
}

export function fromMaybe<Failure, Success>(
  error: Failure,
  value: Maybe<Success>
): Effect<unknown, Failure, Success> {
  return value.tag === "Nothing" ? fail(error) : succeed(value.value)
}

export function attempt<Environment, Failure, Success>(
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, never, Either<Failure, Success>> {
  return planned({
    source: effect as ErasedEffect,
    onSuccess: Right,
    onFailure: Left,
    returns: "success",
  })
}

export function mapError<Environment, Failure, NextFailure, Success>(
  mapper: (error: Failure) => NextFailure,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, NextFailure, Success> {
  return planned({
    source: effect as ErasedEffect,
    onFailure: mapper,
    returns: "failure",
  })
}

/**
 * @internal Maps a typed failure of `effect` without racing `effect` against
 * cancellation. `effect` decides when to stop, so a resource that it
 * acquires after a cancellation request is still released by `effect`.
 */
export function mapErrorWithoutRace<Environment, Failure, NextFailure, Success>(
  mapper: (error: Failure) => NextFailure,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, NextFailure, Success> {
  return async (environment, context) => {
    try {
      return await effect(environment, context)
    } catch (error) {
      if (error instanceof TypedFailureSignal) {
        throw new TypedFailureSignal(mapper(error.error as Failure))
      }
      throw error
    }
  }
}

export function recover<Environment, Failure, NextFailure, Success>(
  handler: (error: Failure) => Effect<Environment, NextFailure, Success>,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, NextFailure, Success> {
  return planned({
    source: effect as ErasedEffect,
    onFailure: handler,
    returns: "effect",
  })
}

export function provide<Environment, Failure, Success>(
  environment: Environment,
  effect: Effect<Environment, Failure, Success>
): Effect<unknown, Failure, Success> {
  return (_outer, context) => effect(environment, context)
}

export function service<Environment, Success>(
  select: (environment: Environment) => Success
): Effect<Environment, never, Success> {
  return (environment) => select(environment)
}

export function provideSome<OuterEnvironment, Environment, Failure, Success>(
  project: (environment: OuterEnvironment) => Environment,
  effect: Effect<Environment, Failure, Success>
): Effect<OuterEnvironment, Failure, Success> {
  return (environment, context) => effect(project(environment), context)
}

export function acquireRelease<Environment, Failure, Resource>(
  acquire: Effect<Environment, Failure, Resource>,
  release: (resource: Resource) => Effect<Environment, never, Unit>
): Effect<Environment, Failure, Resource> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    throwIfCancelled(activeContext)
    // Acquisition and registration deliberately do not use
    // awaitWithCancellation. Once acquisition starts, cancellation is observed
    // only after a successful value has an owning finalizer.
    return withResourceAcquisition(activeContext, async () => {
      const resource = await acquire(environment, activeContext)
      const scope = resourceScopeOf(activeContext)
      const finalizerContext = maskedContext(scope, activeContext)
      const registration = scope.register(() =>
        runMasked(activeContext, () =>
          release(resource)(environment, finalizerContext)
        )
      )
      await registration.ready
      throwIfCancelled(activeContext)
      return resource
    })
  }
}

export type EffectSucceeded<Success> = Readonly<{
  tag: "EffectSucceeded"
  value: Success
}>

export type EffectFailed<Failure> = Readonly<{
  tag: "EffectFailed"
  value: Failure
}>

export type EffectCancelled = Readonly<{ tag: "EffectCancelled" }>

/** How the `use` of a `bracket` ended, as its release observes it. */
export type EffectExit<Failure, Success> =
  | EffectSucceeded<Success>
  | EffectFailed<Failure>
  | EffectCancelled

export function EffectSucceeded<Success>(
  value: Success
): EffectSucceeded<Success> {
  return Object.freeze({ tag: "EffectSucceeded", value })
}

export function EffectFailed<Failure>(value: Failure): EffectFailed<Failure> {
  return Object.freeze({ tag: "EffectFailed", value })
}

export const EffectCancelled: EffectCancelled = /* @__PURE__ */ Object.freeze({
  tag: "EffectCancelled",
})

// A defect is not an EffectExit value; only these helpers tell it apart.
type GuardedExit<Failure, Success> =
  | EffectExit<Failure, Success>
  | Readonly<{ tag: "EffectDefect" }>

const guardedDefect: GuardedExit<never, never> = Object.freeze({
  tag: "EffectDefect",
})

/**
 * Acquires without cancellation, registers the release in the current scope
 * before any checkpoint, and runs it masked exactly once after `use` ends.
 * Cancellation leaves the release to the scope that observes it; every other
 * end runs the release here, then repeats how `use` ended.
 */
function guarded<Environment, Failure, Resource, Success>(
  acquire: Effect<Environment, Failure, Resource>,
  use: (resource: Resource) => Effect<Environment, Failure, Success>,
  release: (
    resource: Resource,
    exit: GuardedExit<Failure, Success>
  ) => Effect<Environment, never, Unit>
): Effect<Environment, Failure, Success> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    throwIfCancelled(activeContext)
    const scope = resourceScopeOf(activeContext)
    let exit: GuardedExit<Failure, Success> = EffectCancelled
    let released: Promise<void> | undefined
    const releaseOnce = (resource: Resource): Promise<void> => {
      released ??= (async () => {
        await runMasked(activeContext, () =>
          release(resource, exit)(
            environment,
            maskedContext(scope, activeContext)
          )
        )
      })()
      return released
    }
    const { resource, registration } = await withResourceAcquisition(
      activeContext,
      async () => {
        const resource = await acquire(environment, activeContext)
        const registration = scope.registerBodyExit(() => releaseOnce(resource))
        await registration.ready
        return { resource, registration }
      }
    )
    throwIfCancelled(activeContext)
    let value: Success
    try {
      value = await awaitWithCancellation(
        use(resource)(environment, activeContext),
        activeContext
      )
    } catch (error) {
      if (isEffectCancellation(error)) throw error
      exit =
        error instanceof TypedFailureSignal
          ? EffectFailed(error.error as Failure)
          : guardedDefect
      try {
        await runResourceFinalizer(() => releaseOnce(resource))
      } catch (releaseDefect) {
        // A release defect wins over a typed failure, and follows a defect.
        throw exit === guardedDefect
          ? defectWithSuppressed([error, releaseDefect])
          : releaseDefect
      } finally {
        registration.unregister()
      }
      throw error
    }
    exit = EffectSucceeded(value)
    // The release stays registered while it runs, so a cancellation that
    // closes the scope meanwhile waits for this same release.
    try {
      await runResourceFinalizer(() => releaseOnce(resource))
    } finally {
      registration.unregister()
    }
    throwIfCancelled(activeContext)
    return value
  }
}

/**
 * Runs `release` once after `use` ends in any way, with how it ended. A
 * defect in `use` reaches the release as `EffectCancelled`.
 */
export function bracket<Environment, Failure, Resource, Success>(
  acquire: Effect<Environment, Failure, Resource>,
  use: (resource: Resource) => Effect<Environment, Failure, Success>,
  release: (
    resource: Resource
  ) => (exit: EffectExit<Failure, Success>) => Effect<Environment, never, Unit>
): Effect<Environment, Failure, Success> {
  return guarded(acquire, use, (resource, exit) =>
    release(resource)(exit.tag === "EffectDefect" ? EffectCancelled : exit)
  )
}

/** Runs `finalizer` after `effect` ends in any way. */
export function ensuring<Environment, Failure, Success>(
  finalizer: Effect<Environment, never, Unit>,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, Failure, Success> {
  return guarded(
    succeed(unit),
    () => effect,
    () => finalizer
  )
}

/** Runs `finalizer` only when `effect` is cancelled. */
export function onCancel<Environment, Failure, Success>(
  finalizer: Effect<Environment, never, Unit>,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, Failure, Success> {
  return guarded(
    succeed(unit),
    () => effect,
    (_resource, exit) =>
      exit.tag === "EffectCancelled" ? finalizer : succeed(unit)
  )
}

export function scoped<Environment, Failure, Success>(
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, Failure, Success> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    const outerScope = resourceScopeOf(activeContext)
    const innerScope = new ResourceScope()
    const innerContext = contextWithResourceScope(activeContext, innerScope)
    const registration = outerScope.registerBodyExit(() => innerScope.close())
    await registration.ready
    // A parent cancellation must observe this same lexical close, including
    // its failure. Unregister only after success; otherwise an early abort
    // can consume the source rejection before the parent drains cleanup.
    let value: Success
    try {
      value = await awaitWithCancellation(
        effect(environment, innerContext),
        innerContext
      )
    } catch (error) {
      try {
        await innerScope.close()
      } catch (cleanupDefect) {
        // It wins over a typed failure, and follows a defect.
        throw error instanceof TypedFailureSignal || isEffectCancellation(error)
          ? cleanupDefect
          : defectWithSuppressed([error, cleanupDefect])
      }
      registration.unregister()
      throw error
    }
    await innerScope.close()
    registration.unregister()
    return value
  }
}

export type FiberSucceeded<Success> = Readonly<{
  tag: "FiberSucceeded"
  value: Success
}>

export type FiberFailed<Failure> = Readonly<{
  tag: "FiberFailed"
  value: Failure
}>

export type FiberCancelled = Readonly<{ tag: "FiberCancelled" }>

export type FiberExit<Failure, Success> =
  | FiberSucceeded<Success>
  | FiberFailed<Failure>
  | FiberCancelled

const fiberBrand: unique symbol = Symbol("seseragi.fiber")

export type Fiber<Failure, Success> = Readonly<{
  readonly [fiberBrand]: (failure: Failure) => Success
}>

type FiberState<Failure, Success> = {
  readonly execution: EffectExecution
  readonly completion: Promise<FiberExit<Failure, Success>>
  readonly turn: Turn
  exit: FiberExit<Failure, Success> | undefined
  /** Set with `exit`, and when the Fiber ended with a defect. */
  ended: boolean
}

const fibers = new WeakMap<object, FiberState<unknown, unknown>>()

export function FiberSucceeded<Success>(
  value: Success
): FiberSucceeded<Success> {
  return Object.freeze({ tag: "FiberSucceeded", value })
}

export function FiberFailed<Failure>(value: Failure): FiberFailed<Failure> {
  return Object.freeze({ tag: "FiberFailed", value })
}

export const FiberCancelled: FiberCancelled = /* @__PURE__ */ Object.freeze({
  tag: "FiberCancelled",
})

function fiberState<Failure, Success>(
  fiber: Fiber<Failure, Success>
): FiberState<Failure, Success> {
  const state = fibers.get(fiber)
  if (state === undefined) {
    throw new TypeError("Fiber value does not use the runtime brand")
  }
  return state as FiberState<Failure, Success>
}

// `decidedIn` is the turn in which the interruption was decided. The timers
// that a cancellation takes are no checkpoints, but the other Fibers go on
// meanwhile, so this one may be in a later turn or have ended by now.
async function interruptFiberState<Failure, Success>(
  state: FiberState<Failure, Success>,
  context: EffectContext,
  decidedIn = turnOf(context).id
): Promise<void> {
  const owner = turnOf(context)
  const interruptedIn = state.turn.id
  const waiting = turnAndParents(owner).filter(
    (turn) => !turn.interrupting.has(state.turn)
  )
  for (const turn of waiting) turn.interrupting.add(state.turn)
  try {
    if (state.exit === undefined) await state.execution.cancel()
    await state.completion
  } finally {
    for (const turn of waiting) turn.interrupting.delete(state.turn)
    // Its turn counts only when its cleanup passed a checkpoint.
    if (state.turn.id > interruptedIn) {
      owner.id = Math.max(owner.id, state.turn.id)
    }
    // A release that was running in that turn is waited for to its end.
    for (const { began, ended } of state.turn.releases) {
      if (began <= decidedIn && decidedIn < ended) {
        owner.id = Math.max(owner.id, ended)
      }
    }
  }
}

/** Waits for a Fiber, and enters the turn it ended in. */
async function awaitFiberState<Failure, Success>(
  state: FiberState<Failure, Success>,
  context: EffectContext
): Promise<FiberExit<Failure, Success>> {
  const waits = !state.ended
  if (waits) reachCheckpoint(context)
  try {
    const exit = await awaitWithCancellation(state.completion, context)
    if (waits) completeWait(context)
    return exit
  } finally {
    // A cancelled Fiber stays in the turn that it was cancelled in.
    if (state.ended && !context.signal.aborted) enterFiberTurn(state, context)
  }
}

function enterFiberTurn(
  state: FiberState<unknown, unknown>,
  context: EffectContext
): void {
  enterTurn(context, state.turn.id)
  // Work that a Fiber waited for in its own turn counts as its own.
  const turn = turnOf(context)
  if (turn.id === state.turn.id) turn.steps += state.turn.steps
}

// Counts the Effect steps of every Fiber; see `endsInTurn`.
let effectSteps = 0
// How many microtasks may pass without an Effect step before the Fibers count
// as waiting, and how many a turn may take at most, so that a Fiber that never
// waits does not suspend the one that asks.
const idleMicrotasks = 256
const turnBudget = 100_000
// The value of `effectSteps` when that many last passed. Until another step,
// asking about the next Fiber need not let as many pass again.
let quietSteps = -1

// Whether `state` ends no later than in the turn `limit`. It waits
// while the Fiber can still end in that turn. Only microtasks run meanwhile,
// so no Fiber resumes from a timer or host event. Only the quiet timer turn that
// ends a cancellation is waited for, as it is no checkpoint.
async function endsInTurn(
  state: { readonly turn: Turn; readonly ended: boolean },
  limit: number,
  context: EffectContext
): Promise<boolean> {
  // `state` can ask the same about a Fiber of its own. It takes no step then,
  // but it has not reached a checkpoint, so whoever asks about it waits.
  const asking = turnAndParents(turnOf(context))
  let steps = effectSteps
  let idle = steps === quietSteps ? idleMicrotasks : 0
  let quiet = false
  for (const turn of asking) turn.asking += 1
  try {
    for (let spent = 0; spent < turnBudget && !state.ended; spent += 1) {
      if (!turnWithin(state.turn, limit)) return false
      if (awaitsDrain(state.turn, limit)) {
        // Whoever asks about this Fiber has to let the timer run too.
        for (const turn of asking) turn.draining += 1
        await nextTimerTurn()
        for (const turn of asking) turn.draining -= 1
        idle = 0
        continue
      }
      await undefined
      idle = effectSteps === steps && state.turn.asking === 0 ? idle + 1 : 0
      steps = effectSteps
      if (idle > idleMicrotasks) {
        quiet = true
        return false
      }
    }
    return state.ended && turnWithin(state.turn, limit)
  } finally {
    for (const turn of asking) turn.asking -= 1
    // The one that asked goes on now, which others have to wait for.
    effectSteps += 1
    if (quiet) quietSteps = effectSteps
  }
}

/**
 * Internal: whether the work of `branch` settles no later than in the turn
 * `limit`; see `endsInTurn`.
 */
export function settlesInTurn(
  branch: EffectContext,
  settled: () => boolean,
  limit: number,
  context: EffectContext
): Promise<boolean> {
  const state = {
    turn: turnOf(branch),
    get ended() {
      return settled()
    },
  }
  return endsInTurn(state, limit, context)
}

/** Internal: counts a step that is no Effect, such as a pull of a stream. */
export function countStep(): void {
  effectSteps += 1
}

/**
 * Internal: lets the work that this turn can still do run, until `settled` or
 * until nothing takes a step. It never waits for a later turn.
 */
export async function settleTurn(settled: () => boolean): Promise<void> {
  let steps = effectSteps
  let idle = 0
  for (let spent = 0; spent < turnBudget && !settled(); spent += 1) {
    await undefined
    idle = effectSteps === steps ? idle + 1 : 0
    steps = effectSteps
    if (idle >= 64) return
  }
}

function spawnFiber<Environment, Failure, Success>(
  effect: Effect<Environment, Failure, Success>,
  environment: Environment,
  context: EffectContext,
  // The body waits for a branch, but not for a Fiber that `fork` starts.
  kind: "branch" | "child"
): Fiber<Failure, Success> {
  throwIfCancelled(context)
  const execution = createEffectExecution(context, false, kind === "branch")
  const turn = startedTurn(turnOf(context), execution.context)
  turns.set(execution.context.signal, turn)
  let resolveCompletion = (_exit: FiberExit<Failure, Success>): void =>
    undefined
  let rejectCompletion = (_error: unknown): void => undefined
  const completion = new Promise<FiberExit<Failure, Success>>(
    (resolve, reject) => {
      resolveCompletion = resolve
      rejectCompletion = reject
    }
  )
  void completion.catch(() => undefined)
  const state: FiberState<Failure, Success> = {
    execution,
    completion,
    turn,
    exit: undefined,
    ended: false,
  }
  const fiber = Object.freeze({}) as Fiber<Failure, Success>
  fibers.set(fiber, state as FiberState<unknown, unknown>)
  const scope = resourceScopeOf(context)
  const interrupt = (): Promise<void> => interruptFiberState(state, context)
  const registration =
    kind === "branch"
      ? scope.registerBodyExit(interrupt)
      : scope.registerChild(interrupt)

  void registration.ready.then(async () => {
    try {
      const value = await awaitWithCancellation(
        effect(environment, execution.context),
        execution.context
      )
      await execution.close()
      state.exit = FiberSucceeded(value)
      resolveCompletion(state.exit)
    } catch (error) {
      if (isEffectCancellation(error)) {
        try {
          startPostponed(turn, execution.context.signal)
          await execution.cancel()
          state.exit = FiberCancelled
          resolveCompletion(state.exit)
        } catch (cleanupDefect) {
          rejectCompletion(cleanupDefect)
        }
      } else if (error instanceof TypedFailureSignal) {
        try {
          await execution.close()
          state.exit = FiberFailed(error.error as Failure)
          resolveCompletion(state.exit)
        } catch (cleanupDefect) {
          rejectCompletion(cleanupDefect)
        }
      } else {
        try {
          await execution.close()
          rejectCompletion(error)
        } catch (cleanupDefect) {
          rejectCompletion(defectWithSuppressed([error, cleanupDefect]))
        }
      }
    } finally {
      state.ended = true
      registration.unregister()
    }
  }, rejectCompletion)
  return fiber
}

export function fork<Environment, Failure, Success>(
  effect: Effect<Environment, Failure, Success>
): Effect<Environment, never, Fiber<Failure, Success>> {
  return (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    return spawnFiber(effect, environment, activeContext, "child")
  }
}

export function awaitFiber<Failure, Success>(
  fiber: Fiber<Failure, Success>
): Effect<unknown, never, FiberExit<Failure, Success>> {
  return (_environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    return awaitFiberState(fiberState<Failure, Success>(fiber), activeContext)
  }
}

export function poll<Failure, Success>(
  fiber: Fiber<Failure, Success>
): Effect<unknown, never, Maybe<FiberExit<Failure, Success>>> {
  return () => {
    const exit = fiberState<Failure, Success>(fiber).exit
    return exit === undefined ? Nothing : Just(exit)
  }
}

export function join<Failure, Success>(
  fiber: Fiber<Failure, Success>
): Effect<unknown, Failure, Success> {
  return async (_environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    return resumeFiberExit(
      await awaitFiberState(fiberState<Failure, Success>(fiber), activeContext)
    )
  }
}

export function interrupt<Failure, Success>(
  fiber: Fiber<Failure, Success>
): Effect<unknown, never, Unit> {
  return async (_environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    const state = fiberState<Failure, Success>(fiber)
    const waits = !state.ended
    const interrupted = interruptFiberState(state, activeContext)
    // A checkpoint can end this Fiber before it observes a cleanup defect.
    interrupted.catch(() => undefined)
    if (waits) reachCheckpoint(activeContext)
    await awaitWithCancellation(interrupted, activeContext)
    if (waits) completeWait(activeContext)
    return undefined
  }
}

export function yieldNow(_unit?: Unit): Effect<unknown, never, Unit> {
  return async (_environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    reachCheckpoint(activeContext)
    const activity = activityOf(activeContext)
    activity.yielding += 1
    try {
      await awaitWithCancellation(
        new Promise<void>((resolve) => {
          let held = 0
          const resume = (): void => {
            if (quietTimers > 0 && held < mostHolds) {
              held += 1
              nextMacrotask(resume)
              return
            }
            activity.yieldEnds?.()
            resolve()
          }
          nextMacrotask(resume)
        }),
        activeContext
      )
    } finally {
      activity.yielding -= 1
    }
    passCheckpoint(activeContext)
    return undefined
  }
}

function resumeFiberExit<Failure, Success>(
  exit: FiberExit<Failure, Success>
): Success {
  switch (exit.tag) {
    case "FiberSucceeded":
      return exit.value
    case "FiberFailed":
      throw new TypedFailureSignal(exit.value)
    case "FiberCancelled":
      throw new EffectCancellation()
  }
}

export function race<Environment, Failure, Success>(
  left: Effect<Environment, Failure, Success>,
  right: Effect<Environment, Failure, Success>
): Effect<Environment, Failure, Success> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    const { exit } = await raceFibers(left, right, environment, activeContext)
    return resumeFiberExit(exit)
  }
}

// Runs both Effects as Fibers and returns the exit of the first that ends.
// When the right side ends first and the left one can still end in the same
// turn, the left one is waited for and wins.
async function raceFibers<Environment, Failure, Left, Right>(
  left: Effect<Environment, Failure, Left>,
  right: Effect<Environment, Failure, Right>,
  environment: Environment,
  context: EffectContext
): Promise<
  | Readonly<{ side: "left"; exit: FiberExit<Failure, Left> }>
  | Readonly<{ side: "right"; exit: FiberExit<Failure, Right> }>
> {
  const leftState = fiberState<Failure, Left>(
    spawnFiber(left, environment, context, "branch")
  )
  const rightState = fiberState<Failure, Right>(
    spawnFiber(right, environment, context, "branch")
  )
  // Either side may also end with a defect, which its completion reports.
  const isLeft = (): boolean => true
  const isRight = (): boolean => false
  try {
    reachCheckpoint(context)
    const leftFirst = await awaitWithCancellation(
      Promise.race([
        leftState.completion.then(isLeft, isLeft),
        rightState.completion.then(isRight, isRight),
      ]),
      context
    )
    // Closing a stream or a scope can take timers, which are no checkpoints.
    // So the right side may still end in a turn before the one the left side
    // ended in, and only then does it win.
    const leftWins = leftFirst
      ? !(
          rightState.turn.id < leftState.turn.id &&
          (await awaitWithCancellation(
            endsInTurn(rightState, leftState.turn.id - 1, context),
            context
          ))
        )
      : await awaitWithCancellation(
          endsInTurn(leftState, rightState.turn.id, context),
          context
        )
    if (leftWins) {
      await interruptFiberState(rightState, context, leftState.turn.id)
      const exit = await awaitFiberState(leftState, context)
      completeWait(context)
      return { side: "left", exit }
    }
    await interruptFiberState(leftState, context, rightState.turn.id)
    const exit = await awaitFiberState(rightState, context)
    completeWait(context)
    return { side: "right", exit }
  } catch (error) {
    await Promise.allSettled([
      interruptFiberState(leftState, context),
      interruptFiberState(rightState, context),
    ])
    throw error
  }
}

export function parallel<Environment, Failure, Success>(
  effects: ReadonlyArray<Effect<Environment, Failure, Success>>
): Effect<Environment, Failure, ReadonlyArray<Success>> {
  return (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    return traverseParallelValues(
      Number.POSITIVE_INFINITY,
      (effect) => effect,
      effects,
      environment,
      activeContext
    )
  }
}

export type ParallelismError = Readonly<{
  tag: "NonPositiveParallelism"
  value: number
}>

const parallelismBrand: unique symbol = Symbol("seseragi.parallelism")

export type Parallelism = Readonly<{
  readonly [parallelismBrand]: true
  readonly limit: number
}>

export function NonPositiveParallelism(value: number): ParallelismError {
  return Object.freeze({ tag: "NonPositiveParallelism", value })
}

export function parallelism(
  value: number
): Either<ParallelismError, Parallelism> {
  return Number.isSafeInteger(value) && value > 0
    ? Right(Object.freeze({ limit: value }) as Parallelism)
    : Left(NonPositiveParallelism(value))
}

const unlimitedParallelism = Object.freeze({
  limit: Number.POSITIVE_INFINITY,
}) as Parallelism

export function unboundedParallelism(_unit?: Unit): Parallelism {
  return unlimitedParallelism
}

type RuntimeReducible<Collection, Element> = Readonly<{
  reduce: <Accumulator>(
    initial: Accumulator
  ) => (
    step: (accumulator: Accumulator) => (value: Element) => Accumulator
  ) => (values: Collection) => Accumulator
}>

function reducibleValues<Collection, Element>(
  dictionary: RuntimeReducible<Collection, Element>,
  values: Collection
): ReadonlyArray<Element> {
  return dictionary.reduce<Element[]>([])((items) => (value) => {
    items.push(value)
    return items
  })(values)
}

// The failure of the earliest turn, and of the lowest input index in it. The
// first failure seen need not be that one: cancelling Fibers and closing a scope
// take timers, which are no checkpoints, while other Fibers go on.
async function earliestFailure<Failure, Success>(
  active: ReadonlyMap<number, FiberState<Failure, Success>>,
  [first, failed]: readonly [number, FiberFailed<Failure>],
  context: EffectContext
): Promise<TypedFailureSignal<Failure>> {
  let earliest = first
  let value = failed.value
  let turn = (active.get(first) as FiberState<Failure, Success>).turn.id
  // The Fibers start in input order, so the map holds them in it.
  for (const [index, state] of active) {
    if (index === first) continue
    const limit = index < earliest ? turn : turn - 1
    if (state.turn.id > limit) continue
    if (!(await endsInTurn(state, limit, context))) continue
    const exit = await state.completion
    if (exit.tag !== "FiberFailed") continue
    earliest = index
    value = exit.value
    turn = state.turn.id
  }
  enterTurn(context, turn)
  return new TypedFailureSignal(value)
}

async function traverseParallelValues<Environment, Failure, Element, Success>(
  limit: number,
  action: (value: Element) => Effect<Environment, Failure, Success>,
  values: ReadonlyArray<Element>,
  environment: Environment,
  context: EffectContext
): Promise<ReadonlyArray<Success>> {
  const results: Success[] = new Array(values.length)
  const active = new Map<number, FiberState<Failure, Success>>()
  // The indices of the Fibers that ended, in the order they ended.
  let ended: number[] = []
  // One Promise for all of them. Racing the Fibers again whenever one ends
  // would take time and memory quadratic in their number.
  let nextEnd: Readonly<{
    resolve: () => void
    reject: (error: unknown) => void
  }> = { resolve: () => undefined, reject: () => undefined }
  // The Fibers whose turns are still to be entered. A Fiber that ended in an
  // earlier turn may be seen later and fail, so entering a turn at once would
  // make this one look as if it could no longer end in the earlier turn.
  let passed: FiberState<Failure, Success>[] = []
  const enterPassed = (): void => {
    for (const state of passed) enterFiberTurn(state, context)
    passed = []
  }
  let nextIndex = 0
  const start = (index: number): void => {
    const fiber = spawnFiber(
      action(values[index] as Element),
      environment,
      context,
      "branch"
    )
    const state = fiberState<Failure, Success>(fiber)
    active.set(index, state)
    void state.completion.then(
      () => {
        ended.push(index)
        nextEnd.resolve()
      },
      (error: unknown) => {
        ended.push(index)
        nextEnd.reject(error)
      }
    )
  }
  const fill = (): void => {
    if (nextIndex < values.length) enterPassed()
    while (nextIndex < values.length && active.size < limit) {
      start(nextIndex)
      nextIndex += 1
    }
  }

  try {
    fill()
    while (active.size > 0) {
      reachCheckpoint(context)
      const oneEnded = new Promise<void>((resolve, reject) => {
        nextEnd = { resolve, reject }
        if (ended.length > 0) resolve()
      })
      await awaitWithCancellation(oneEnded, context)
      await Promise.resolve()
      const settled = ended
      ended = []
      let failed: readonly [number, FiberFailed<Failure>] | undefined
      let cancelled = false
      for (const index of settled) {
        const state = active.get(index) as FiberState<Failure, Success>
        const exit = await awaitWithCancellation(state.completion, context)
        if (exit.tag === "FiberFailed") {
          failed ??= [index, exit]
        } else if (exit.tag === "FiberCancelled") {
          cancelled = true
        } else {
          results[index] = exit.value
          active.delete(index)
          passed.push(state)
        }
      }
      if (failed !== undefined)
        throw await awaitWithCancellation(
          earliestFailure(active, failed, context),
          context
        )
      if (cancelled) throw new EffectCancellation()
      fill()
    }
    enterPassed()
    if (values.length > 0) completeWait(context)
    return results
  } catch (error) {
    await Promise.allSettled(
      [...active.values()].map((state) => interruptFiberState(state, context))
    )
    throw error
  }
}

/** Explicit normal-success control for sequential Effect traversal. */
export type LoopControl = Readonly<{ tag: "Continue" } | { tag: "Break" }>
export const Continue: LoopControl = /* @__PURE__ */ Object.freeze({
  tag: "Continue",
})
export const Break: LoopControl = /* @__PURE__ */ Object.freeze({
  tag: "Break",
})

export function forEachUntil<Collection, Environment, Failure, Element>(
  action: (value: Element) => Effect<Environment, Failure, LoopControl>,
  values: Collection,
  dictionary: RuntimeDictionary
): Effect<Environment, Failure, Unit> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    throwIfCancelled(activeContext)
    const iterable = dictionary as Iterable<Collection, Element>
    let iterator = iterable.iterate(values)
    while (true) {
      throwIfCancelled(activeContext)
      const step = iterator.next()
      if (step.tag === "Nothing") return undefined
      const [value, rest] = step.value
      throwIfCancelled(activeContext)
      const control = await awaitWithCancellation(
        action(value)(environment, activeContext),
        activeContext
      )
      if (control.tag === "Break") return undefined
      iterator = rest
    }
  }
}

export function forEachParallel<Collection, Environment, Failure, Element>(
  concurrency: Parallelism,
  action: (value: Element) => Effect<Environment, Failure, Unit>,
  values: Collection,
  dictionary: RuntimeReducible<Collection, Element>
): Effect<Environment, Failure, Unit> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    await traverseParallelValues(
      concurrency.limit,
      action,
      reducibleValues(dictionary, values),
      environment,
      activeContext
    )
    return undefined
  }
}

export function traverseParallel<
  Collection,
  Environment,
  Failure,
  Element,
  Success,
>(
  concurrency: Parallelism,
  action: (value: Element) => Effect<Environment, Failure, Success>,
  values: Collection,
  dictionary: RuntimeReducible<Collection, Element>
): Effect<Environment, Failure, ReadonlyArray<Success>> {
  return (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    return traverseParallelValues(
      concurrency.limit,
      action,
      reducibleValues(dictionary, values),
      environment,
      activeContext
    )
  }
}

export type ClockRequirement = Readonly<{
  clock: Readonly<{
    sleep: (duration: Duration, context: EffectContext) => Promise<Unit>
  }>
}>

export type ScheduleStop = Readonly<{ tag: "ScheduleStop" }>
export type ScheduleContinue = Readonly<{
  tag: "ScheduleContinue"
  value: Duration
}>
export type ScheduleDecision = ScheduleStop | ScheduleContinue
export type ScheduleError = Readonly<{
  tag: "NegativeRecurrences"
  value: number
}>

const scheduleBrand: unique symbol = Symbol("seseragi.schedule")
export type Schedule<Input> = Readonly<{
  readonly [scheduleBrand]: true
  readonly decide: (observation: number, input: Input) => ScheduleDecision
}>

export const ScheduleStop: ScheduleStop = /* @__PURE__ */ Object.freeze({
  tag: "ScheduleStop",
})

export function ScheduleContinue(value: Duration): ScheduleContinue {
  return Object.freeze({ tag: "ScheduleContinue", value })
}

export function NegativeRecurrences(value: number): ScheduleError {
  return Object.freeze({ tag: "NegativeRecurrences", value })
}

function scheduleOf<Input>(
  decide: (observation: number, input: Input) => ScheduleDecision
): Schedule<Input> {
  return Object.freeze({ decide }) as Schedule<Input>
}

/** `effects.schedule`. A Seseragi decide takes its arguments one at a time. */
export function schedule<Input>(
  decide: (observation: number) => (input: Input) => ScheduleDecision
): Schedule<Input> {
  return scheduleOf((observation, input: Input) => decide(observation)(input))
}

export function recurs<Input>(
  additionalRuns: number
): Either<ScheduleError, Schedule<Input>> {
  if (!Number.isSafeInteger(additionalRuns) || additionalRuns < 0) {
    return Left(NegativeRecurrences(additionalRuns))
  }
  return Right(
    scheduleOf((observation) =>
      observation <= additionalRuns
        ? ScheduleContinue(createDuration(0n))
        : ScheduleStop
    )
  )
}

export function spaced<Input>(
  additionalRuns: number,
  delay: Duration
): Either<ScheduleError, Schedule<Input>> {
  if (!Number.isSafeInteger(additionalRuns) || additionalRuns < 0) {
    return Left(NegativeRecurrences(additionalRuns))
  }
  return Right(
    scheduleOf((observation) =>
      observation <= additionalRuns ? ScheduleContinue(delay) : ScheduleStop
    )
  )
}

export function whileInput<Input>(
  predicate: (input: Input) => boolean
): Schedule<Input> {
  return scheduleOf((_observation, input: Input) =>
    predicate(input) ? ScheduleContinue(createDuration(0n)) : ScheduleStop
  )
}

export function retry<Environment, Failure, Success>(
  policy: Schedule<Failure>,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment & ClockRequirement, Failure, Success> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    let observation = 0
    while (true) {
      try {
        return await awaitWithCancellation(
          effect(environment, activeContext),
          activeContext
        )
      } catch (error) {
        if (isEffectCancellation(error)) throw error
        if (!(error instanceof TypedFailureSignal)) throw error
        observation += 1
        const decision = policy.decide(observation, error.error as Failure)
        if (decision.tag === "ScheduleStop") throw error
        await sleepWithClock(environment, decision.value, activeContext)
      }
    }
  }
}

export function repeat<Environment, Failure, Success>(
  policy: Schedule<Success>,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment & ClockRequirement, Failure, Success> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    let observation = 0
    while (true) {
      const value = await awaitWithCancellation(
        effect(environment, activeContext),
        activeContext
      )
      observation += 1
      const decision = policy.decide(observation, value)
      if (decision.tag === "ScheduleStop") return value
      await sleepWithClock(environment, decision.value, activeContext)
    }
  }
}

export function timeout<Environment, Failure, Success>(
  duration: Duration,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment & ClockRequirement, Failure, Maybe<Success>> {
  return raceWithTimeout<Environment, Failure, Success, Maybe<Success>>(
    duration,
    effect,
    (value) => Just(value),
    () => Nothing
  )
}

export function timeoutFail<Environment, Failure, Success>(
  error: Failure,
  duration: Duration,
  effect: Effect<Environment, Failure, Success>
): Effect<Environment & ClockRequirement, Failure, Success> {
  return raceWithTimeout(
    duration,
    effect,
    (value) => value,
    () => {
      throw new TypedFailureSignal(error)
    }
  )
}

async function sleepWithClock(
  environment: ClockRequirement,
  duration: Duration,
  context: EffectContext
): Promise<Unit> {
  reachCheckpoint(context)
  const slept = await awaitWithCancellation(
    environment.clock.sleep(duration, context),
    context
  )
  passCheckpoint(context)
  return slept
}

function raceWithTimeout<Environment, Failure, Success, Result>(
  duration: Duration,
  effect: Effect<Environment, Failure, Success>,
  completed: (value: Success) => Result,
  expired: () => Result
): Effect<Environment & ClockRequirement, Failure, Result> {
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    // The source is the left side, so it wins a tie with the timer.
    const outcome = await raceFibers<
      Environment & ClockRequirement,
      Failure,
      Success,
      Unit
    >(
      effect,
      (clock, timer = activeContext) => sleepWithClock(clock, duration, timer),
      environment,
      activeContext
    )
    if (outcome.side === "left") return completed(resumeFiberExit(outcome.exit))
    resumeFiberExit(outcome.exit)
    return expired()
  }
}

export async function run<Environment, Failure, Success>(
  effect: Effect<Environment, Failure, Success>,
  environment: Environment,
  context?: EffectContext
): Promise<EffectResult<Failure, Success>> {
  const ownedExecution =
    context === undefined ? createEffectExecution() : undefined
  const activeContext = context ?? ownedExecution?.context
  if (activeContext === undefined) {
    throw new TypeError("Effect execution context is unavailable")
  }
  let result: EffectResult<Failure, Success> | undefined
  let stopped: { readonly error: unknown } | undefined
  try {
    throwIfCancelled(activeContext)
    result = {
      kind: "success",
      value: await awaitWithCancellation(
        effect(environment, activeContext),
        activeContext
      ),
    }
  } catch (error) {
    if (error instanceof TypedFailureSignal) {
      result = { kind: "failure", error: error.error as Failure }
    } else {
      stopped = { error }
    }
  }
  try {
    await ownedExecution?.close()
  } catch (cleanupDefect) {
    // It follows a defect of the effect, which happened first.
    throw stopped === undefined || isEffectCancellation(stopped.error)
      ? cleanupDefect
      : defectWithSuppressed([stopped.error, cleanupDefect])
  }
  if (stopped !== undefined) throw stopped.error
  return result as EffectResult<Failure, Success>
}

async function runCancellationCleanup(
  cleanup: EffectCancellationCleanup,
  failures: unknown[] | undefined
): Promise<void> {
  try {
    await cleanup()
  } catch (error) {
    // A cancelled UI must not be resurrected by cleanup defects.
    failures?.push(error)
  }
}

// Many waits share the signal of one execution. The host looks a listener up
// from the first one to remove it, so each signal gets a single listener.
const cancellationWaits = new WeakMap<AbortSignal, Set<() => void>>()

function cancellationWaitsOf(signal: AbortSignal): Set<() => void> {
  const known = cancellationWaits.get(signal)
  if (known !== undefined) return known
  const waits = new Set<() => void>()
  cancellationWaits.set(signal, waits)
  signal.addEventListener(
    "abort",
    () => {
      for (const abort of [...waits]) abort()
    },
    { once: true }
  )
  return waits
}

function awaitWithCancellation<Success>(
  value: Promise<Success> | Success,
  context: EffectContext
): Promise<Success> {
  effectSteps += 1
  const waits = cancellationWaitsOf(context.signal)
  return new Promise((resolve, reject) => {
    let settled = false
    const finish = (settle: () => void): void => {
      if (settled) return
      settled = true
      effectSteps += 1
      waits.delete(abort)
      settle()
    }
    const abort = (): void => finish(() => reject(new EffectCancellation()))
    waits.add(abort)
    void Promise.resolve(value).then(
      (success) => {
        if (context.signal.aborted) {
          abort()
          return
        }
        finish(() => resolve(success))
      },
      (error: unknown) => finish(() => reject(error))
    )
    // Observe an already-cancelled context only after consuming rejection
    // from the value, which may have cancelled synchronously during creation.
    if (context.signal.aborted) abort()
  })
}

/** Internal checkpoint used by sibling runtime modules. */
export function awaitEffectValue<Success>(
  value: Promise<Success> | Success,
  context: EffectContext
): Promise<Success> {
  return awaitWithCancellation(value, context)
}
