import {
  createEffectExecution,
  type Effect,
  type EffectContext,
  type Unit,
  unit,
} from "./effect"

const signalBrand = Symbol("seseragi.signal")
const mutableSignalBrand = Symbol("seseragi.mutable-signal")
const signalChangeBrand = Symbol("seseragi.signal-change")
const signalStateBrand = Symbol("seseragi.signal-state")
const subscriptionBrand = Symbol("seseragi.subscription")
const cancelSubscriptionBrand = Symbol("seseragi.cancel-subscription")

type SignalState = {
  // The value and the revision are those of `settledEpoch`. Read them through
  // `currentOf` and `revisionOf`, which bring them up to date.
  value: unknown
  // The epoch in which the value last changed.
  revision: number
  settledEpoch: number
  // Brings the state up to date, or returns a signal that must be up to date
  // first. Absent for a mutable signal, which always is.
  readonly refresh: (() => SignalState | undefined) | undefined
  dependencies: readonly SignalState[]
  depth: number
  readonly subscribers: Set<Subscriber>
  // The signals derived from this one that have a subscriber or lead to one.
  // An update visits only these.
  readonly dependents: Set<SignalState>
  // Rises with the time of the first of the current subscribers.
  subscriptionOrder: number
}

type Subscriber = {
  active: boolean
  readonly environment: unknown
  readonly context: EffectContext
  readonly observer: (value: unknown) => Effect<unknown, never, Unit>
  readonly source: SignalState
  // The epoch of the last commit the subscriber has already seen. A
  // publication still notifying when it subscribes skips it.
  readonly since: number
  // The values that arrived while the observer received the value current at
  // the subscription. Absent once it has caught up.
  missed: unknown[] | undefined
}

export type Signal<Value> = {
  readonly [signalBrand]: true
  readonly [signalStateBrand]: SignalState
  readonly current: () => Value
}

export type MutableSignal<Value> = Signal<Value> & {
  readonly [mutableSignalBrand]: true
  readonly commit: (value: Value) => void
}

export type SignalChange = {
  readonly [signalChangeBrand]: true
  readonly stage: (values: StagedValues) => void
}

export type Subscription = {
  readonly [subscriptionBrand]: true
  readonly [cancelSubscriptionBrand]: () => void
}

type UnknownMutableSignal = MutableSignal<unknown>
type StagedValues = Map<UnknownMutableSignal, unknown>
type QueuedTransaction = {
  readonly changes: readonly SignalChange[]
}

let signalEpoch = 0
let publicationActive = false
let publicationSequence = 0
let activePublicationId: number | undefined
let subscriptionSequence = 0
const publishedRevisions = new WeakMap<SignalState, number>()
const queuedTransactions: QueuedTransaction[] = []

function mutable<Value>(initial: Value): MutableSignal<Value> {
  const state: SignalState = {
    value: initial,
    revision: 0,
    settledEpoch: signalEpoch,
    refresh: undefined,
    dependencies: [],
    depth: 0,
    subscribers: new Set(),
    dependents: new Set(),
    subscriptionOrder: 0,
  }
  return Object.freeze({
    ...signalOf<Value>(state),
    [mutableSignalBrand]: true as const,
    commit: (value: Value) => {
      state.value = value
      state.revision = signalEpoch + 1
    },
  })
}

function derived<Value>(
  evaluate: () => Value,
  dependencies: readonly Signal<unknown>[]
): Signal<Value> {
  const dependencyStates = dependencies.map(signalState)
  const state: SignalState = {
    value: undefined,
    revision: 0,
    settledEpoch: -1,
    refresh: () => {
      const unsettled = dependencyStates.find(needsRefresh)
      if (unsettled !== undefined) return unsettled
      state.value = evaluate()
      state.revision = maximum(dependencyStates, ({ revision }) => revision)
      return undefined
    },
    dependencies: dependencyStates,
    depth: depthAbove(dependencyStates),
    subscribers: new Set(),
    dependents: new Set(),
    subscriptionOrder: 0,
  }
  return signalOf(state)
}

function signalOf<Value>(state: SignalState): Signal<Value> {
  return Object.freeze({
    [signalBrand]: true as const,
    [signalStateBrand]: state,
    current: () => currentOf(state) as Value,
  })
}

function maximum(
  states: readonly SignalState[],
  measure: (state: SignalState) => number
): number {
  return states.reduce((most, state) => Math.max(most, measure(state)), 0)
}

function depthAbove(dependencies: readonly SignalState[]): number {
  return dependencies.length === 0
    ? 0
    : maximum(dependencies, ({ depth }) => depth) + 1
}

function needsRefresh(state: SignalState): boolean {
  return state.refresh !== undefined && state.settledEpoch !== signalEpoch
}

// Signals can be derived from one another to any depth, so this keeps its own
// stack. Each signal is evaluated at most once in an epoch.
function settle(source: SignalState): void {
  const waiting = [source]
  while (waiting.length > 0) {
    const state = waiting[waiting.length - 1] as SignalState
    if (needsRefresh(state)) {
      const unsettled = state.refresh?.()
      if (unsettled !== undefined) {
        waiting.push(unsettled)
        continue
      }
      state.settledEpoch = signalEpoch
    }
    waiting.pop()
  }
}

function currentOf(state: SignalState): unknown {
  settle(state)
  return state.value
}

function revisionOf(state: SignalState): number {
  settle(state)
  return state.revision
}

function signalState(source: Signal<unknown>): SignalState {
  return source[signalStateBrand]
}

function change(stage: (values: StagedValues) => void): SignalChange {
  return Object.freeze({
    [signalChangeBrand]: true as const,
    stage,
  })
}

function stagedValue<Value>(
  values: StagedValues,
  target: MutableSignal<Value>
): Value {
  if (values.has(target as UnknownMutableSignal)) {
    return values.get(target as UnknownMutableSignal) as Value
  }
  return target.current()
}

export function make<Value>(
  initial: Value
): Effect<unknown, never, MutableSignal<Value>> {
  return () => mutable(initial)
}

export function read<Value>(
  source: Signal<Value>
): Effect<unknown, never, Value> {
  return () => source.current()
}

export function set<Value>(
  value: Value
): (target: MutableSignal<Value>) => Effect<unknown, never, Unit>
export function set<Value>(
  value: Value,
  target: MutableSignal<Value>
): Effect<unknown, never, Unit>
export function set<Value>(
  value: Value,
  target?: MutableSignal<Value>
):
  | Effect<unknown, never, Unit>
  | ((target: MutableSignal<Value>) => Effect<unknown, never, Unit>) {
  if (target === undefined) {
    return (target: MutableSignal<Value>) => set(value, target)
  }
  return transaction([planSet(value, target)])
}

export function update<Value>(
  mapper: (value: Value) => Value
): (target: MutableSignal<Value>) => Effect<unknown, never, Unit>
export function update<Value>(
  mapper: (value: Value) => Value,
  target: MutableSignal<Value>
): Effect<unknown, never, Unit>
export function update<Value>(
  mapper: (value: Value) => Value,
  target?: MutableSignal<Value>
):
  | Effect<unknown, never, Unit>
  | ((target: MutableSignal<Value>) => Effect<unknown, never, Unit>) {
  if (target === undefined) {
    return (target: MutableSignal<Value>) => update(mapper, target)
  }
  return transaction([planUpdate(mapper, target)])
}

export function planSet<Value>(
  value: Value
): (target: MutableSignal<Value>) => SignalChange
export function planSet<Value>(
  value: Value,
  target: MutableSignal<Value>
): SignalChange
export function planSet<Value>(
  value: Value,
  target?: MutableSignal<Value>
): SignalChange | ((target: MutableSignal<Value>) => SignalChange) {
  if (target === undefined) {
    return (target) => planSet(value, target)
  }
  return change((values) => {
    values.set(target as UnknownMutableSignal, value)
  })
}

export function planUpdate<Value>(
  mapper: (value: Value) => Value
): (target: MutableSignal<Value>) => SignalChange
export function planUpdate<Value>(
  mapper: (value: Value) => Value,
  target: MutableSignal<Value>
): SignalChange
export function planUpdate<Value>(
  mapper: (value: Value) => Value,
  target?: MutableSignal<Value>
): SignalChange | ((target: MutableSignal<Value>) => SignalChange) {
  if (target === undefined) {
    return (target) => planUpdate(mapper, target)
  }
  return change((values) => {
    values.set(
      target as UnknownMutableSignal,
      mapper(stagedValue(values, target))
    )
  })
}

export function transaction(
  changes: readonly SignalChange[]
): Effect<unknown, never, Unit> {
  return () => {
    if (publicationActive) {
      queuedTransactions.push({ changes })
      return unit
    }

    const changed = commitChanges(changes)
    const notification = publish(changed)
    return notification === undefined ? unit : finishPublication(notification)
  }
}

function commitChanges(changes: readonly SignalChange[]): Set<SignalState> {
  const values: StagedValues = new Map()
  for (const planned of changes) {
    planned.stage(values)
  }
  if (values.size === 0) {
    return new Set()
  }
  const changed = new Set<SignalState>()
  for (const [target, value] of values) {
    target.commit(value)
    changed.add(signalState(target))
  }
  signalEpoch += 1
  return changed
}

function publish(changed: ReadonlySet<SignalState>): Promise<Unit> | undefined {
  const candidates = subscribedSignalsFrom(changed)
  if (candidates.length === 0) {
    return undefined
  }

  for (const source of candidates) {
    settle(source)
  }
  const signals: SignalState[] = []
  for (const source of candidates) {
    const revision = revisionOf(source)
    if (publishedRevisions.get(source) === revision) {
      continue
    }
    publishedRevisions.set(source, revision)
    signals.push(source)
  }
  if (signals.length === 0) {
    return undefined
  }
  signals.sort((left, right) => left.depth - right.depth)
  publicationActive = true
  publicationSequence += 1
  activePublicationId = publicationSequence
  return notifySubscribers(signals, signalEpoch)
}

/** @internal Used only to correlate opt-in runtime instrumentation. */
export function publicationIdForInstrumentation(): number | undefined {
  return activePublicationId
}

/** The signals with a subscriber that a change can reach, oldest first. */
function subscribedSignalsFrom(
  changed: ReadonlySet<SignalState>
): SignalState[] {
  const reached = new Set(changed)
  // A set also visits what is added to it on the way.
  for (const state of reached) {
    for (const dependent of state.dependents) reached.add(dependent)
  }
  return [...reached]
    .filter((state) => state.subscribers.size > 0)
    .sort((left, right) => left.subscriptionOrder - right.subscriptionOrder)
}

function isWatched(state: SignalState): boolean {
  return state.subscribers.size > 0 || state.dependents.size > 0
}

/** Makes the signals that `source` is derived from lead to it. */
function linkDependencies(source: SignalState): void {
  const waiting = [source]
  for (let state = waiting.pop(); state !== undefined; state = waiting.pop()) {
    for (const dependency of state.dependencies) {
      if (!isWatched(dependency)) waiting.push(dependency)
      dependency.dependents.add(state)
    }
  }
}

/** Undoes `linkDependencies` for each signal that nothing watches any more. */
function unlinkUnwatched(source: SignalState): void {
  const waiting = [source]
  for (let state = waiting.pop(); state !== undefined; state = waiting.pop()) {
    if (isWatched(state)) continue
    for (const dependency of state.dependencies) {
      if (dependency.dependents.delete(state)) waiting.push(dependency)
    }
  }
}

async function notifySubscribers(
  signals: readonly SignalState[],
  epoch: number
): Promise<Unit> {
  let firstDefect: unknown
  for (const source of signals) {
    const value = currentOf(source)
    for (const subscriber of [...source.subscribers]) {
      if (!subscriber.active || subscriber.since >= epoch) {
        continue
      }
      if (subscriber.missed !== undefined) {
        subscriber.missed.push(value)
        continue
      }
      try {
        await subscriber.observer(value)(
          subscriber.environment,
          subscriber.context
        )
      } catch (error) {
        cancelSubscriber(subscriber)
        firstDefect ??= error
      }
    }
  }
  if (firstDefect !== undefined) {
    throw firstDefect
  }
  return unit
}

async function finishPublication(initial: Promise<Unit>): Promise<Unit> {
  let firstDefect: unknown
  try {
    await initial
  } catch (error) {
    firstDefect = error
  } finally {
    publicationActive = false
    activePublicationId = undefined
  }

  while (queuedTransactions.length > 0) {
    const queued = queuedTransactions.shift()
    if (queued === undefined) {
      break
    }
    try {
      const changed = commitChanges(queued.changes)
      const notification = publish(changed)
      if (notification !== undefined) {
        await notification
      }
    } catch (error) {
      firstDefect ??= error
    } finally {
      publicationActive = false
      activePublicationId = undefined
    }
  }

  if (firstDefect !== undefined) {
    throw firstDefect
  }
  return unit
}

export function map<Value, Result>(
  mapper: (value: Value) => Result
): (source: Signal<Value>) => Signal<Result>
export function map<Value, Result>(
  mapper: (value: Value) => Result,
  source: Signal<Value>
): Signal<Result>
export function map<Value, Result>(
  mapper: (value: Value) => Result,
  source?: Signal<Value>
): Signal<Result> | ((source: Signal<Value>) => Signal<Result>) {
  if (source === undefined) {
    return (source) => map(mapper, source)
  }
  return derived(() => mapper(source.current()), [source])
}

export function combine<Left, Right, Result>(
  mapper: (left: Left) => (right: Right) => Result
): (left: Signal<Left>) => (right: Signal<Right>) => Signal<Result>
export function combine<Left, Right, Result>(
  mapper: (left: Left) => (right: Right) => Result,
  left: Signal<Left>
): (right: Signal<Right>) => Signal<Result>
export function combine<Left, Right, Result>(
  mapper: (left: Left) => (right: Right) => Result,
  left: Signal<Left>,
  right: Signal<Right>
): Signal<Result>
export function combine<Left, Right, Result>(
  mapper: (left: Left) => (right: Right) => Result,
  left?: Signal<Left>,
  right?: Signal<Right>
):
  | Signal<Result>
  | ((left: Signal<Left>) => (right: Signal<Right>) => Signal<Result>)
  | ((right: Signal<Right>) => Signal<Result>) {
  if (left === undefined) {
    return (left: Signal<Left>) => (right: Signal<Right>) =>
      combine(mapper, left, right)
  }
  if (right === undefined) {
    return (right: Signal<Right>) => combine(mapper, left, right)
  }
  return derived(() => mapper(left.current())(right.current()), [left, right])
}

export function constant<Value>(value: Value): Signal<Value> {
  return derived(() => value, [])
}

export function distinct<Value>(
  equals: (left: Value) => (right: Value) => boolean
): (source: Signal<Value>) => Signal<Value>
export function distinct<Value>(
  equals: (left: Value) => (right: Value) => boolean,
  source: Signal<Value>
): Signal<Value>
export function distinct<Value>(
  equals: (left: Value) => (right: Value) => boolean,
  source?: Signal<Value>
): Signal<Value> | ((source: Signal<Value>) => Signal<Value>) {
  if (source === undefined) {
    return (source: Signal<Value>) => distinct(equals, source)
  }

  const sourceState = signalState(source)
  let sourceRevision = revisionOf(sourceState)
  const state: SignalState = {
    value: sourceState.value,
    revision: 0,
    settledEpoch: signalEpoch,
    refresh: () => {
      if (needsRefresh(sourceState)) return sourceState
      if (sourceState.revision !== sourceRevision) {
        const candidate = sourceState.value as Value
        sourceRevision = sourceState.revision
        if (!equals(state.value as Value)(candidate)) {
          state.value = candidate
          state.revision = signalEpoch
        }
      }
      return undefined
    },
    dependencies: [sourceState],
    depth: depthAbove([sourceState]),
    subscribers: new Set(),
    dependents: new Set(),
    subscriptionOrder: 0,
  }
  return signalOf(state)
}

export const signalFunctor = /* @__PURE__ */ Object.freeze({ map })

export const signalApplicative = /* @__PURE__ */ (() =>
  Object.freeze({
    ...signalFunctor,
    pure: constant,
    apply:
      <Value, Result>(functions: Signal<(value: Value) => Result>) =>
      (values: Signal<Value>): Signal<Result> =>
        combine(
          (f: (value: Value) => Result) => (value: Value) => f(value),
          functions,
          values
        ),
  }))()

export function switchMap<Value, Result>(
  mapper: (value: Value) => Signal<Result>
): (source: Signal<Value>) => Signal<Result>
export function switchMap<Value, Result>(
  mapper: (value: Value) => Signal<Result>,
  source: Signal<Value>
): Signal<Result>
export function switchMap<Value, Result>(
  mapper: (value: Value) => Signal<Result>,
  source?: Signal<Value>
): Signal<Result> | ((source: Signal<Value>) => Signal<Result>) {
  if (source === undefined) {
    return (source: Signal<Value>) => switchMap(mapper, source)
  }

  const outerState = signalState(source)
  let outerRevision = revisionOf(outerState)
  let selectedState = signalState(mapper(outerState.value as Value))
  let selectedRevision = revisionOf(selectedState)
  const dependencies = [outerState, selectedState]
  const state: SignalState = {
    value: selectedState.value,
    revision: 0,
    settledEpoch: signalEpoch,
    refresh: () => {
      if (needsRefresh(outerState)) return outerState
      if (outerState.revision !== outerRevision) {
        const previous = selectedState
        selectedState = signalState(mapper(outerState.value as Value))
        outerRevision = outerState.revision
        // No revision equals this, so the new signal counts as a change.
        selectedRevision = -1
        state.dependencies = [outerState, selectedState]
        state.depth = depthAbove(state.dependencies)
        if (isWatched(state)) {
          linkDependencies(state)
          if (
            !state.dependencies.includes(previous) &&
            previous.dependents.delete(state)
          ) {
            unlinkUnwatched(previous)
          }
        }
      }
      if (needsRefresh(selectedState)) return selectedState
      if (selectedState.revision !== selectedRevision) {
        selectedRevision = selectedState.revision
        state.revision = signalEpoch
      }
      state.value = selectedState.value
      return undefined
    },
    dependencies,
    depth: depthAbove(dependencies),
    subscribers: new Set(),
    dependents: new Set(),
    subscriptionOrder: 0,
  }
  return signalOf(state)
}

export function subscribe<Environment, Value>(
  observer: (value: Value) => Effect<Environment, never, Unit>
): (source: Signal<Value>) => Effect<Environment, never, Subscription>
export function subscribe<Environment, Value>(
  observer: (value: Value) => Effect<Environment, never, Unit>,
  source: Signal<Value>
): Effect<Environment, never, Subscription>
export function subscribe<Environment, Value>(
  observer: (value: Value) => Effect<Environment, never, Unit>,
  source?: Signal<Value>
):
  | Effect<Environment, never, Subscription>
  | ((source: Signal<Value>) => Effect<Environment, never, Subscription>) {
  if (source === undefined) {
    return (source: Signal<Value>) => subscribe(observer, source)
  }
  return async (environment: Environment, context?: EffectContext) => {
    const activeContext = context ?? createEffectExecution().context
    // Registered first, so an update made while the observer runs is not
    // lost. The observer receives it after the current value.
    const missed: Value[] = [source.current()]
    const subscriber = register(observer, source, environment, activeContext)
    subscriber.missed = missed
    try {
      while (subscriber.active && missed.length > 0) {
        await observer(missed.shift() as Value)(environment, activeContext)
      }
    } catch (error) {
      cancelSubscriber(subscriber)
      throw error
    }
    subscriber.missed = undefined
    return subscriptionOf(subscriber)
  }
}

/*
 * Reads the current value and registers `observer` for later changes in one
 * synchronous step, so no transaction can commit in between. Unlike
 * `subscribe`, the observer does not receive the current value. The streams
 * built from a Signal use this.
 */
export function observeChanges<Value>(
  observer: (value: Value) => Effect<unknown, never, Unit>,
  source: Signal<Value>,
  environment: unknown,
  context: EffectContext
): { readonly current: Value; readonly subscription: Subscription } {
  const current = source.current()
  const subscriber = register(observer, source, environment, context)
  return { current, subscription: subscriptionOf(subscriber) }
}

function register<Environment, Value>(
  observer: (value: Value) => Effect<Environment, never, Unit>,
  source: Signal<Value>,
  environment: Environment,
  context: EffectContext
): Subscriber {
  const state = signalState(source)
  if (state.subscribers.size === 0) {
    publishedRevisions.set(state, revisionOf(state))
    subscriptionSequence += 1
    state.subscriptionOrder = subscriptionSequence
    if (!isWatched(state)) linkDependencies(state)
  }
  const subscriber: Subscriber = {
    active: true,
    environment,
    context,
    observer: observer as (value: unknown) => Effect<unknown, never, Unit>,
    source: state,
    since: signalEpoch,
    missed: undefined,
  }
  state.subscribers.add(subscriber)
  return subscriber
}

function subscriptionOf(subscriber: Subscriber): Subscription {
  return Object.freeze({
    [subscriptionBrand]: true as const,
    [cancelSubscriptionBrand]: () => cancelSubscriber(subscriber),
  })
}

export function unsubscribe(
  subscription: Subscription
): Effect<unknown, never, Unit> {
  return () => {
    subscription[cancelSubscriptionBrand]()
    return unit
  }
}

function cancelSubscriber(subscriber: Subscriber): void {
  if (!subscriber.active) {
    return
  }
  subscriber.active = false
  subscriber.source.subscribers.delete(subscriber)
  if (subscriber.source.subscribers.size === 0) {
    publishedRevisions.delete(subscriber.source)
    unlinkUnwatched(subscriber.source)
  }
}
