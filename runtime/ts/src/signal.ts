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
  readonly current: () => unknown
  dependencies: readonly SignalState[]
  depth: number
  readonly revision: () => number
  readonly subscribers: Set<Subscriber>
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
const subscribedSignals = new Set<SignalState>()
const publishedRevisions = new WeakMap<SignalState, number>()
const queuedTransactions: QueuedTransaction[] = []

function mutable<Value>(initial: Value): MutableSignal<Value> {
  let current = initial
  let revision = 0
  const subscribers = new Set<Subscriber>()
  const state: SignalState = {
    current: () => current,
    dependencies: [],
    depth: 0,
    revision: () => revision,
    subscribers,
  }
  return Object.freeze({
    [signalBrand]: true as const,
    [mutableSignalBrand]: true as const,
    [signalStateBrand]: state,
    current: () => current,
    commit: (value: Value) => {
      current = value
      revision += 1
    },
  })
}

function derived<Value>(
  evaluate: () => Value,
  dependencies: readonly Signal<unknown>[]
): Signal<Value> {
  let cachedEpoch = -1
  let cached: Value
  const current = () => {
    if (cachedEpoch !== signalEpoch) {
      cached = evaluate()
      cachedEpoch = signalEpoch
    }
    return cached
  }
  const dependencyStates = dependencies.map(signalState)
  const state: SignalState = {
    current,
    dependencies: dependencyStates,
    depth:
      dependencyStates.length === 0
        ? 0
        : Math.max(...dependencyStates.map((dependency) => dependency.depth)) +
          1,
    revision: () =>
      dependencyStates.reduce(
        (revision, dependency) => revision + dependency.revision(),
        0
      ),
    subscribers: new Set(),
  }
  return Object.freeze({
    [signalBrand]: true as const,
    [signalStateBrand]: state,
    current,
  })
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
  if (changed.size === 0 || subscribedSignals.size === 0) {
    return undefined
  }

  const affected = new Map<SignalState, boolean>()
  const candidates = [...subscribedSignals].filter((source) =>
    signalWasAffected(source, changed, affected)
  )
  if (candidates.length === 0) {
    return undefined
  }

  for (const source of candidates) {
    source.current()
  }
  const signals: SignalState[] = []
  for (const source of candidates) {
    const revision = source.revision()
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

function signalWasAffected(
  source: SignalState,
  changed: ReadonlySet<SignalState>,
  memo: Map<SignalState, boolean>
): boolean {
  if (changed.has(source)) {
    return true
  }
  const cached = memo.get(source)
  if (cached !== undefined) {
    return cached
  }
  const affected = source.dependencies.some((dependency) =>
    signalWasAffected(dependency, changed, memo)
  )
  memo.set(source, affected)
  return affected
}

async function notifySubscribers(
  signals: readonly SignalState[],
  epoch: number
): Promise<Unit> {
  let firstDefect: unknown
  for (const source of signals) {
    const value = source.current()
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
  let sourceRevision = sourceState.revision()
  let cachedEpoch = signalEpoch
  let cached = source.current()
  let revision = 0
  const current = () => {
    if (cachedEpoch !== signalEpoch) {
      const nextSourceRevision = sourceState.revision()
      if (nextSourceRevision !== sourceRevision) {
        const candidate = source.current()
        sourceRevision = nextSourceRevision
        if (!equals(cached)(candidate)) {
          cached = candidate
          revision += 1
        }
      }
      cachedEpoch = signalEpoch
    }
    return cached
  }
  const state: SignalState = {
    current,
    dependencies: [sourceState],
    depth: sourceState.depth + 1,
    revision: () => {
      current()
      return revision
    },
    subscribers: new Set(),
  }
  return Object.freeze({
    [signalBrand]: true as const,
    [signalStateBrand]: state,
    current,
  })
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
  let outerRevision = outerState.revision()
  let selected = mapper(source.current())
  let selectedState = signalState(selected)
  let selectedRevision = selectedState.revision()
  let revision = 0
  let cachedEpoch = signalEpoch
  let cached = selected.current()
  const state: SignalState = {
    current: () => current(),
    dependencies: [outerState, selectedState],
    depth: Math.max(outerState.depth, selectedState.depth) + 1,
    revision: () => {
      current()
      return revision
    },
    subscribers: new Set(),
  }
  const current = () => {
    if (cachedEpoch !== signalEpoch) {
      let changed = false
      const nextOuterRevision = outerState.revision()
      if (nextOuterRevision !== outerRevision) {
        selected = mapper(source.current())
        selectedState = signalState(selected)
        outerRevision = nextOuterRevision
        selectedRevision = selectedState.revision()
        state.dependencies = [outerState, selectedState]
        state.depth = Math.max(outerState.depth, selectedState.depth) + 1
        changed = true
      } else {
        const nextSelectedRevision = selectedState.revision()
        if (nextSelectedRevision !== selectedRevision) {
          selectedRevision = nextSelectedRevision
          changed = true
        }
      }
      cached = selected.current()
      cachedEpoch = signalEpoch
      if (changed) {
        revision += 1
      }
    }
    return cached
  }
  return Object.freeze({
    [signalBrand]: true as const,
    [signalStateBrand]: state,
    current,
  })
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
    publishedRevisions.set(state, state.revision())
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
  subscribedSignals.add(state)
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
    subscribedSignals.delete(subscriber.source)
    publishedRevisions.delete(subscriber.source)
  }
}
