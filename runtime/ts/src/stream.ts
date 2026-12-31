import { defectWithSuppressed } from "./cleanup-defect"
import { type Duration, durationNanoseconds } from "./clock-value"
import { type Iterable, NonPositiveSize, type SizeError } from "./collection"
import {
  awaitEffectValue,
  type ClockRequirement,
  countStep,
  createEffectExecution,
  currentTurn,
  type Effect,
  type EffectContext,
  type EffectExecution,
  enterTurn,
  executionAcquiring,
  fail as failEffect,
  forkTurn,
  handOverExecution,
  isEffectCancellation,
  isTypedFailureSignal,
  mapError as mapEffectError,
  mapErrorWithoutRace,
  registerBodyExit,
  settlesInTurn,
  shareTurn,
  throwIfCancelled,
  type Unit,
  unit,
  withResourceAcquisition,
  yieldNow,
} from "./effect"
import type { Iterator as SeseragiIterator } from "./iterator"
import { type Either, Left, type Maybe, Right } from "./sum"
import type { RuntimeDictionary } from "./traversable"

const streamBrand: unique symbol = Symbol("seseragi.stream")
const bufferCapacityBrand: unique symbol = Symbol("seseragi.buffer-capacity")

export type BufferCapacityError = Readonly<{
  tag: "NonPositiveBufferCapacity"
  value: number
}>

export type BufferCapacity = Readonly<{
  readonly [bufferCapacityBrand]: true
  readonly value: number
}>

/**
 * `next` runs in the context it is given, or else in the one the stream was
 * opened with. A stream that pulls its sources concurrently, as `zip` does,
 * gives each pull its own context, so it can stop a pull and still close the
 * cursor in the context the stream was opened with.
 */
export type StreamCursor<Value> = Readonly<{
  next: (context?: EffectContext) => Promise<IteratorResult<Value>>
  close: () => Promise<void>
}>

// The brand keeps the failure in the type. As in Effect, a Stream that needs
// fewer services or never fails fits where more services or a failure are
// allowed.
export type Stream<Environment, Failure, Value> = Readonly<{
  readonly [streamBrand]: (environment: Environment) => Failure
  readonly open: (
    environment: Environment,
    context: EffectContext
  ) => Promise<StreamCursor<Value>> | StreamCursor<Value>
}>

/**
 * Shared pull bridge for Provider adapters. Each call to `pull` represents one
 * positive unit of downstream demand. The factory is invoked independently for
 * every terminal execution, and `close` must be idempotent.
 */
export type PullStreamSource<Value> = Readonly<{
  pull: (context: EffectContext) => Promise<IteratorResult<Value>>
  close: () => void | Promise<void>
}>

export function fromPull<Environment, Failure, Value>(
  factory: (
    environment: Environment,
    context: EffectContext
  ) => Promise<PullStreamSource<Value>> | PullStreamSource<Value>
): Stream<Environment, Failure, Value> {
  return makeStream(async (environment, context) => {
    const source = await factory(environment, context)
    let closed = false
    const close = async (): Promise<void> => {
      if (closed) return
      closed = true
      await source.close()
    }
    return Object.freeze({
      async next(pull = context) {
        if (closed) return done()
        throwIfCancelled(pull)
        return awaitEffectValue(source.pull(pull), pull)
      },
      close,
    })
  })
}

const emptyStream: Stream<unknown, never, never> = /* @__PURE__ */ makeStream(
  () => cursor(async () => done())
)

export const empty = (_unit?: Unit): Stream<unknown, never, never> =>
  emptyStream

export function singleton<Value>(value: Value): Stream<unknown, never, Value> {
  return makeStream(() => {
    let emitted = false
    return cursor(async () => {
      if (emitted) return done()
      emitted = true
      return item(value)
    })
  })
}

export function fromArray<Value>(
  values: ReadonlyArray<Value>
): Stream<unknown, never, Value> {
  const snapshot = values.slice()
  return makeStream(() => {
    let index = 0
    return cursor(async () =>
      index < snapshot.length ? item(snapshot[index++] as Value) : done()
    )
  })
}

export function fromIterable<Collection, Value>(
  values: Collection,
  dictionary: Iterable<Collection, Value> | RuntimeDictionary
): Stream<unknown, never, Value> {
  return makeStream(() => {
    let iterator: SeseragiIterator<Value> = (
      dictionary as Iterable<Collection, Value>
    ).iterate(values)
    return cursor(async () => {
      const result = iterator.next()
      if (result.tag === "Nothing") return done()
      const [value, next] = result.value
      iterator = next
      return item(value)
    })
  })
}

export function fromEffect<Environment, Failure, Value>(
  effect: Effect<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return makeStream((environment, context) => {
    let state: "pending" | "emitted" = "pending"
    return cursor(async (pull = context) => {
      if (state === "emitted") return done()
      state = "emitted"
      return item(await awaitEffectValue(effect(environment, pull), pull))
    })
  })
}

export function unfold<State, Value>(
  step: (state: State) => Maybe<readonly [Value, State]>,
  initial: State
): Stream<unknown, never, Value> {
  return makeStream(() => {
    let state = initial
    return cursor(async () => {
      const result = step(state)
      if (result.tag === "Nothing") return done()
      const [value, next] = result.value
      state = next
      return item(value)
    })
  })
}

export function map<Environment, Failure, Value, Result>(
  mapper: (value: Value) => Result,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Result> {
  return transform(source, async (sourceCursor, pull) => {
    const result = await sourceCursor.next(pull)
    return result.done ? done() : item(mapper(result.value))
  })
}

export function filter<Environment, Failure, Value>(
  predicate: (value: Value) => boolean,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return transform(source, async (sourceCursor, pull) => {
    while (true) {
      const result = await sourceCursor.next(pull)
      if (result.done || predicate(result.value)) return result
    }
  })
}

export function filterMap<Environment, Failure, Value, Result>(
  mapper: (value: Value) => Maybe<Result>,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Result> {
  return transform(source, async (sourceCursor, pull) => {
    while (true) {
      const result = await sourceCursor.next(pull)
      if (result.done) return done()
      const mapped = mapper(result.value)
      if (mapped.tag === "Just") return item(mapped.value)
    }
  })
}

export function mapError<Environment, Failure, NextFailure, Value>(
  mapper: (failure: Failure) => NextFailure,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, NextFailure, Value> {
  return makeStream(async (environment, context) => {
    // A failure to open the source is mapped too. Opening is not raced
    // against cancellation: the source releases what it opens late, as an
    // HTTP response that arrives after the request was cancelled.
    const sourceCursor = await mapErrorWithoutRace(mapper, ((
      openEnvironment: Environment,
      openContext: EffectContext
    ) => source.open(openEnvironment, openContext)) as Effect<
      Environment,
      Failure,
      StreamCursor<Value>
    >)(environment, context)
    return Object.freeze({
      next: async (pull = context) =>
        await mapEffectError(mapper, ((_environment, pullContext) =>
          sourceCursor.next(pullContext)) as Effect<
          Environment,
          Failure,
          IteratorResult<Value>
        >)(environment, pull),
      close: sourceCursor.close,
    })
  })
}

export function flatMap<Environment, Failure, Value, Result>(
  mapper: (value: Value) => Stream<Environment, Failure, Result>,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Result> {
  return makeStream(async (environment, context) => {
    const outer = await source.open(environment, context)
    let inner: OwnedCursor<Result> | undefined
    // A close that comes while the inner stream is closing waits for it.
    let innerClosing: Promise<void> = Promise.resolve()
    const closeInner = (): Promise<void> => {
      if (inner !== undefined) {
        innerClosing = inner.close()
        inner = undefined
      }
      return innerClosing
    }
    return cursor(
      async (pull = context) => {
        while (true) {
          if (inner !== undefined) {
            const result = await inner.cursor.next(pull)
            if (!result.done) return result
            await closeInner()
          }
          // The pull for the next value and the inner stream it opens share
          // one execution, so the inner cursor's close can still use what
          // that pull acquired.
          const opened = await duringPull(context, pull, async (element) => {
            const result = await outer.next(element)
            return result.done
              ? undefined
              : await mapper(result.value).open(environment, element)
          })
          if (opened === undefined) return done()
          inner = opened
        }
      },
      async () => {
        await closeAll([{ close: closeInner }, outer])
      }
    )
  })
}

export function take<Environment, Failure, Value>(
  count: number,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return makeStream(async (environment, context) => {
    const sourceCursor = await source.open(environment, context)
    let remaining = Math.max(0, count)
    let closed = false
    const close = async (): Promise<void> => {
      if (closed) return
      closed = true
      await sourceCursor.close()
    }
    return Object.freeze({
      async next(pull = context) {
        if (remaining <= 0) {
          await close()
          return done()
        }
        const result = await sourceCursor.next(pull)
        if (result.done) {
          await close()
          return result
        }
        remaining -= 1
        return result
      },
      close,
    })
  })
}

export function drop<Environment, Failure, Value>(
  count: number,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return makeStream(async (environment, context) => {
    const sourceCursor = await source.open(environment, context)
    let remaining = Math.max(0, count)
    return cursor(async (pull = context) => {
      while (remaining > 0) {
        const skipped = await sourceCursor.next(pull)
        if (skipped.done) return skipped
        remaining -= 1
      }
      return sourceCursor.next(pull)
    }, sourceCursor.close)
  })
}

/**
 * Groups adjacent values into Arrays of `size`, keeping a shorter final group.
 * Each group pulls only the values it needs; an upstream failure propagates
 * without emitting the partial group.
 */
export function chunk<Environment, Failure, Value>(
  size: number,
  source: Stream<Environment, Failure, Value>
): Either<SizeError, Stream<Environment, Failure, ReadonlyArray<Value>>> {
  if (size <= 0) return Left(NonPositiveSize(size))
  return Right(
    makeStream(async (environment, context) => {
      const sourceCursor = await source.open(environment, context)
      let finished = false
      return cursor(async (pull = context) => {
        const values: Value[] = []
        while (!finished && values.length < size) {
          const result = await sourceCursor.next(pull)
          if (result.done) finished = true
          else values.push(result.value)
        }
        return values.length === 0 ? done() : item(values)
      }, sourceCursor.close)
    })
  )
}

// A stream that `concat` made keeps its parts. Opening it walks the nested
// ones, so that a pull costs the same however many streams are chained.
const concatParts: unique symbol = Symbol("seseragi.stream.concat")

type Concatenated<Environment, Failure, Value> = Stream<
  Environment,
  Failure,
  Value
> & {
  readonly [concatParts]?: Readonly<{
    suffix: Stream<Environment, Failure, Value>
    prefix: Stream<Environment, Failure, Value>
  }>
}

export function concat<Environment, Failure, Value>(
  suffix: Stream<Environment, Failure, Value>,
  prefix: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  type Part = Concatenated<Environment, Failure, Value>
  const open: Part["open"] = async (environment, context) => {
    // The streams still to open; the next one is the last.
    const rest: Part[] = [suffix]
    const firstPart = (part: Part): Part => {
      let first = part
      for (
        let parts = first[concatParts];
        parts !== undefined;
        parts = first[concatParts]
      ) {
        rest.push(parts.suffix)
        first = parts.prefix
      }
      return first
    }
    const opened = await firstPart(prefix).open(environment, context)
    let current: OwnedCursor<Value> = { cursor: opened, close: opened.close }
    return cursor(
      async (pull = context) => {
        while (true) {
          const result = await current.cursor.next(pull)
          if (!result.done) return result
          const following = rest.pop()
          if (following === undefined) return result
          await current.close()
          current = (await duringPull(context, pull, async (opening) =>
            firstPart(following).open(environment, opening)
          )) as OwnedCursor<Value>
        }
      },
      () => current.close()
    )
  }
  return Object.freeze({
    open,
    [concatParts]: Object.freeze({ suffix, prefix }),
  }) as Part
}

export function zip<Environment, Failure, LeftValue, RightValue>(
  right: Stream<Environment, Failure, RightValue>,
  left: Stream<Environment, Failure, LeftValue>
): Stream<Environment, Failure, readonly [LeftValue, RightValue]> {
  return makeStream(async (environment, context) => {
    const leftBranch = await openMergeBranch(left, environment, context)
    const rightBranch = await openMergeBranch(
      right,
      environment,
      context
    ).catch((error) => cleanupThenThrow(error, [() => closeBranch(leftBranch)]))
    const branches: ReadonlyArray<MergeBranch<unknown>> = [
      leftBranch,
      rightBranch,
    ]
    let closed = false
    // Both sides are pulled at once, so a close can start while another is
    // still running; the second one waits for the first to finish.
    const close = onceAsync(async (): Promise<void> => {
      closed = true
      await closeMergeBranches(branches)
    })
    return Object.freeze({
      async next(pull = context) {
        if (closed) return done()
        for (const branch of branches) {
          startMergeDemand(branch, currentTurn(pull))
        }
        while (true) {
          const stopped = earliestArrival(branches, stops)
          if (stopped?.settled !== undefined) {
            // The other side may still stop in the same turn.
            const { turn } = stopped.settled
            await awaitArrivals(branches, turn, pull)
            const chosen =
              earliestArrival(
                branches,
                (outcome) => outcome.kind === "failure" && outcome.turn <= turn
              ) ?? stopped
            const outcome = chosen.settled as MergeSettlement<unknown>
            enterTurn(pull, outcome.turn)
            if (outcome.kind === "failure") {
              chosen.settled = undefined
              return await cleanupThenThrow(outcome.error, [close])
            }
            await close()
            return done()
          }
          const [leftResult, rightResult] = branches.map(
            (branch) => branch.settled
          )
          if (leftResult?.kind === "result" && rightResult?.kind === "result") {
            enterTurn(pull, Math.max(leftResult.turn, rightResult.turn))
            for (const branch of branches) {
              branch.pending = undefined
              branch.settled = undefined
            }
            const leftValue = leftResult.value as IteratorYieldResult<LeftValue>
            const rightValue =
              rightResult.value as IteratorYieldResult<RightValue>
            return item([leftValue.value, rightValue.value] as const)
          }
          await nextArrival(branches)
        }
      },
      close,
    })
  })
}

export function merge<Environment, Failure, Value>(
  right: Stream<Environment, Failure, Value>,
  left: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return makeStream(async (environment, context) => {
    const leftBranch = await openMergeBranch(left, environment, context)
    const rightBranch = await openMergeBranch(
      right,
      environment,
      context
    ).catch((error) => cleanupThenThrow(error, [() => closeBranch(leftBranch)]))
    const branches = [leftBranch, rightBranch] as const
    let closed = false
    // Both sides are pulled at once, so a close can start while another is
    // still running; the second one waits for the first to finish.
    const close = onceAsync(async (): Promise<void> => {
      closed = true
      await closeMergeBranches(branches)
    })
    return Object.freeze({
      async next(pull = context) {
        if (closed) return done()
        while (true) {
          for (const branch of branches) {
            startMergeDemand(branch, currentTurn(pull))
          }
          if (branches.every((branch) => branch.done)) {
            await close()
            return done()
          }
          if (branches.every((branch) => branch.settled === undefined)) {
            await nextArrival(branches)
          }
          // Everything that arrives in this turn is seen before the choice.
          const arrived = branches.flatMap((branch) =>
            branch.settled === undefined ? [] : [branch.settled.turn]
          )
          await awaitArrivals(
            branches,
            Math.max(currentTurn(pull), Math.min(...arrived)),
            pull
          )
          const failed = earliestArrival(
            branches,
            (outcome) => outcome.kind === "failure"
          )
          if (failed?.settled?.kind === "failure") {
            const { error, turn } = failed.settled
            failed.settled = undefined
            enterTurn(pull, turn)
            return await cleanupThenThrow(error, [close])
          }
          const ready = earliestArrival(
            branches,
            (outcome) => outcome.kind === "result"
          )
          if (ready?.settled?.kind === "result") {
            const result = ready.settled.value
            enterTurn(pull, ready.settled.turn)
            ready.pending = undefined
            ready.settled = undefined
            if (result.done) {
              ready.done = true
              continue
            }
            return result
          }
        }
      },
      close,
    })
  })
}

export function NonPositiveBufferCapacity(value: number): BufferCapacityError {
  return Object.freeze({ tag: "NonPositiveBufferCapacity", value })
}

export function bufferCapacity(
  value: number
): Either<BufferCapacityError, BufferCapacity> {
  return Number.isSafeInteger(value) && value > 0
    ? Right(Object.freeze({ value }) as BufferCapacity)
    : Left(NonPositiveBufferCapacity(value))
}

export type DropStrategy =
  | Readonly<{ tag: "DropOldest" }>
  | Readonly<{ tag: "DropLatest" }>

export const DropOldest: DropStrategy = /* @__PURE__ */ Object.freeze({
  tag: "DropOldest",
})

export const DropLatest: DropStrategy = /* @__PURE__ */ Object.freeze({
  tag: "DropLatest",
})

export type BufferOverflowError = Readonly<{
  tag: "BufferOverflow"
  value: number
}>

export function BufferOverflow(value: number): BufferOverflowError {
  return Object.freeze({ tag: "BufferOverflow", value })
}

// What a full buffer does with the next value from its source.
type Overflow = "wait" | "drop-oldest" | "drop-latest" | "fail"

export type SignalStart =
  | Readonly<{ tag: "EmitCurrent" }>
  | Readonly<{ tag: "ChangesOnly" }>

export const EmitCurrent: SignalStart = /* @__PURE__ */ Object.freeze({
  tag: "EmitCurrent",
})

export const ChangesOnly: SignalStart = /* @__PURE__ */ Object.freeze({
  tag: "ChangesOnly",
})

export function buffer<Environment, Failure, Value>(
  capacity: BufferCapacity,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return bufferWith(capacity, source, "wait")
}

/** A full buffer drops the oldest waiting value, or the new one. */
export function bufferDropping<Environment, Failure, Value>(
  strategy: DropStrategy,
  capacity: BufferCapacity,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Failure, Value> {
  return bufferWith(
    capacity,
    source,
    strategy.tag === "DropOldest" ? "drop-oldest" : "drop-latest"
  )
}

/**
 * A full buffer fails once with `Right (BufferOverflow capacity)`; a source
 * failure becomes `Left`.
 */
export function bufferFailing<Environment, Failure, Value>(
  capacity: BufferCapacity,
  source: Stream<Environment, Failure, Value>
): Stream<Environment, Either<Failure, BufferOverflowError>, Value> {
  return bufferWith(
    capacity,
    mapError((failure: Failure) => Left(failure), source) as Stream<
      Environment,
      Either<Failure, BufferOverflowError>,
      Value
    >,
    "fail"
  )
}

function bufferWith<Environment, Failure, Value>(
  capacity: BufferCapacity,
  source: Stream<Environment, Failure, Value>,
  overflow: Overflow
): Stream<Environment, Failure, Value> {
  return makeStream(async (environment, context) => {
    const branch = await openBranch(source, environment, context)
    const values: Value[] = []
    let terminal: "open" | "complete" = "open"
    let failure: unknown
    let change = deferredSignal()
    let space = deferredSignal()
    let closed = false
    const notifyChange = (): void => {
      change.resolve()
      change = deferredSignal()
    }
    const notifySpace = (): void => {
      space.resolve()
      space = deferredSignal()
    }
    const producer = (async () => {
      try {
        while (!closed) {
          while (
            overflow === "wait" &&
            !closed &&
            values.length >= capacity.value
          ) {
            await awaitEffectValue(space.promise, branch.execution.context)
          }
          if (closed) return
          // A buffer that does not wait still lets the event loop run once
          // it is full, so an endless source cannot starve its consumer.
          if (overflow !== "wait" && values.length >= capacity.value) {
            await yieldNow()(environment, branch.execution.context)
            if (closed) return
          }
          const result = await awaitEffectValue(
            pullBranch(branch),
            branch.execution.context
          )
          if (result.done) {
            terminal = "complete"
            await settleBranch(branch, "close")
            notifyChange()
            return
          }
          if (values.length >= capacity.value) {
            if (overflow === "drop-latest") continue
            if (overflow === "drop-oldest") values.shift()
            if (overflow === "fail") {
              // Thrown as the typed failure, which stops the source below.
              failEffect(Right(BufferOverflow(capacity.value)))(
                environment,
                branch.execution.context
              )
            }
          }
          values.push(result.value)
          notifyChange()
        }
      } catch (error) {
        if (!closed) {
          values.length = 0
          failure =
            terminal === "complete"
              ? error
              : await errorAfterCleanup(error, [() => closeBranch(branch)])
          notifyChange()
        }
      }
    })()
    void producer.catch(() => undefined)

    const close = async (): Promise<void> => {
      if (closed) return
      closed = true
      values.length = 0
      notifySpace()
      notifyChange()
      await runCleanups([() => closeBranch(branch), () => producer])
    }
    return Object.freeze({
      async next(pull = context) {
        while (true) {
          if (values.length > 0) {
            const value = values.shift() as Value
            notifySpace()
            return item(value)
          }
          if (failure !== undefined) throw failure
          if (terminal === "complete" || closed) return done()
          await awaitEffectValue(change.promise, pull)
        }
      },
      close,
    })
  })
}

/*
 * `debounce` keeps the newest value and passes it on once `duration` has
 * passed without another one. The source is pulled in a branch, so a pull
 * still running when the timer fires carries over to the next pull. When
 * the source ends, the waiting value comes out at once.
 */
export function debounce<Environment, Failure, Value>(
  duration: Duration,
  source: Stream<Environment, Failure, Value>
): Stream<Environment & ClockRequirement, Failure, Value> {
  if (durationNanoseconds(duration) === 0n) {
    return source as Stream<Environment & ClockRequirement, Failure, Value>
  }
  return makeStream(async (environment, context) => {
    const branch = await openBranch(source, environment, context)
    let running: Promise<IteratorResult<Value>> | undefined
    let waiting: { readonly value: Value } | undefined
    let ended = false
    const pullSource = (): Promise<IteratorResult<Value>> => {
      if (running === undefined) {
        running = pullBranch(branch)
        running.catch(() => undefined)
      }
      return running
    }
    const take = (): Value => {
      const value = (waiting as { readonly value: Value }).value
      waiting = undefined
      return value
    }
    // A timer is cancelled at once when it is no longer needed, but its
    // cleanup is not awaited per value: that would hold every pull for a
    // turn of the event loop. Closing the stream awaits what is left.
    let active: EffectExecution | undefined
    const stopping = backgroundCleanups()
    const stop = (timer: EffectExecution): void => {
      if (active !== timer) return
      active = undefined
      stopping.add(timer.cancel())
    }
    return Object.freeze({
      async next(pull = context) {
        while (true) {
          if (ended) return waiting === undefined ? done() : item(take())
          if (waiting === undefined) {
            const result = await awaitEffectValue(pullSource(), pull)
            running = undefined
            if (result.done) ended = true
            else waiting = { value: result.value }
            continue
          }
          const timer = createEffectExecution(context)
          active = timer
          const expired = environment.clock
            .sleep(duration, timer.context)
            .then(() => undefined)
          expired.catch(() => undefined)
          try {
            // A value that is already there wins over the timer.
            const result = await awaitEffectValue(
              Promise.race([pullSource(), expired]),
              pull
            )
            if (result === undefined) return item(take())
            running = undefined
            if (result.done) ended = true
            else waiting = { value: result.value }
          } finally {
            stop(timer)
          }
        }
      },
      // A pull may still wait with a timer running: stop that timer and the
      // pull first, then wait for every timer's cleanup.
      close: () => {
        if (active !== undefined) stop(active)
        return runCleanups([() => closeBranch(branch), stopping.settle])
      },
    })
  })
}

/*
 * `throttleFirst` passes a value on and then drops the values it pulls
 * until `duration` has passed. The source is pulled in a branch, so a timer
 * that fails can end a pull that is still waiting for the source.
 */
export function throttleFirst<Environment, Failure, Value>(
  duration: Duration,
  source: Stream<Environment, Failure, Value>
): Stream<Environment & ClockRequirement, Failure, Value> {
  if (durationNanoseconds(duration) === 0n) {
    return source as Stream<Environment & ClockRequirement, Failure, Value>
  }
  return makeStream(async (environment, context) => {
    const branch = await openBranch(source, environment, context)
    let running: Promise<IteratorResult<Value>> | undefined
    let window: EffectExecution | undefined
    // The cleanups of windows that ended, which closing the stream awaits.
    const ended = backgroundCleanups()
    let closed = false
    let timerFailure: { readonly error: unknown } | undefined
    // Set only while a pull waits, so no waiter outlives its pull.
    let failWaitingPull: ((error: unknown) => void) | undefined
    const pullSource = (): Promise<IteratorResult<Value>> => {
      if (running === undefined) {
        running = pullBranch(branch)
        running.catch(() => undefined)
      }
      return running
    }
    const openWindow = (): void => {
      const opened = createEffectExecution(context)
      window = opened
      environment.clock.sleep(duration, opened.context).then(
        () => {
          if (window === opened) window = undefined
          ended.add(opened.close())
        },
        (error: unknown) => {
          // Closing the stream cancels the timer; that is not a failure.
          // Any other rejection would keep the window shut for good.
          if (closed || window !== opened) return
          timerFailure = { error }
          failWaitingPull?.(error)
        }
      )
    }
    const close = async (): Promise<void> => {
      closed = true
      await runCleanups([
        () => window?.cancel(),
        () => closeBranch(branch),
        ended.settle,
      ])
    }
    return cursor(async (pull = context) => {
      let resumed = performance.now()
      while (true) {
        if (timerFailure !== undefined) throw timerFailure.error
        const timerFailed = new Promise<never>((_resolve, reject) => {
          failWaitingPull = reject
        })
        let result: IteratorResult<Value>
        try {
          result = await awaitEffectValue(
            Promise.race([pullSource(), timerFailed]),
            pull
          )
        } finally {
          failWaitingPull = undefined
        }
        running = undefined
        if (result.done) return result
        if (window === undefined) {
          openWindow()
          return result
        }
        // Values that are already there keep this loop on microtasks. Let
        // the event loop run now and then, so the timer that reopens the
        // window, and a cancellation, can come through.
        if (performance.now() - resumed >= DROP_YIELD_MILLISECONDS) {
          await yieldNow()(environment, pull)
          resumed = performance.now()
        }
      }
    }, close)
  })
}

// How long `throttleFirst` may keep dropping values without letting the
// event loop run.
const DROP_YIELD_MILLISECONDS = 8

// Cleanups a stream runs in the background until it closes. One that
// succeeds is forgotten; one that fails is kept, so `settle` reports it
// after every other cleanup has finished.
function backgroundCleanups(): Readonly<{
  add: (cleanup: Promise<void>) => void
  settle: () => Promise<void>
}> {
  const pending = new Set<Promise<void>>()
  return Object.freeze({
    add(cleanup: Promise<void>): void {
      pending.add(cleanup)
      cleanup.then(
        () => pending.delete(cleanup),
        () => undefined
      )
    },
    settle: () => settleAll([...pending]),
  })
}

export function runCollect<Environment, Failure, Value>(
  source: Stream<Environment, Failure, Value>
): Effect<Environment, Failure, ReadonlyArray<Value>> {
  return terminal(source, async (sourceCursor, _environment, context) => {
    const values: Value[] = []
    while (true) {
      const result = await awaitEffectValue(sourceCursor.next(), context)
      if (result.done) return values
      values.push(result.value)
    }
  })
}

export function runFold<Environment, Failure, Value, Result>(
  initial: Result,
  step: (result: Result) => (value: Value) => Result,
  source: Stream<Environment, Failure, Value>
): Effect<Environment, Failure, Result> {
  return terminal(source, async (sourceCursor, _environment, context) => {
    let result = initial
    while (true) {
      const next = await awaitEffectValue(sourceCursor.next(), context)
      if (next.done) return result
      result = step(result)(next.value)
    }
  })
}

export function runForEach<Environment, Failure, Value>(
  action: (value: Value) => Effect<Environment, Failure, Unit>,
  source: Stream<Environment, Failure, Value>
): Effect<Environment, Failure, Unit> {
  return terminal(source, async (sourceCursor, environment, context) => {
    while (true) {
      const result = await awaitEffectValue(sourceCursor.next(), context)
      if (result.done) return unit
      await awaitEffectValue(
        action(result.value)(environment, context),
        context
      )
    }
  })
}

// The dictionaries share these functions instead of spreading each other:
// a spread may run getters, so a bundler keeps an unused dictionary, and
// with it the stream code it refers to.
const streamMap =
  <Value, Result>(mapper: (value: Value) => Result) =>
  <Environment, Failure>(source: Stream<Environment, Failure, Value>) =>
    map(mapper, source)

const streamApply =
  <Environment, Failure, Value, Result>(
    functions: Stream<Environment, Failure, (value: Value) => Result>
  ) =>
  (values: Stream<Environment, Failure, Value>) =>
    flatMap((mapper) => map(mapper, values), functions)

export const streamFunctor = /* @__PURE__ */ Object.freeze({ map: streamMap })

export const streamApplicative = /* @__PURE__ */ Object.freeze({
  map: streamMap,
  pure: singleton,
  apply: streamApply,
})

export const streamMonad = /* @__PURE__ */ Object.freeze({
  map: streamMap,
  pure: singleton,
  apply: streamApply,
  flatMap:
    <Environment, Failure, Value, Result>(
      mapper: (value: Value) => Stream<Environment, Failure, Result>
    ) =>
    (source: Stream<Environment, Failure, Value>) =>
      flatMap(mapper, source),
})

/** @internal Shared with `stream-signal.ts`. */
export function makeStream<Environment, Failure, Value>(
  open: Stream<Environment, Failure, Value>["open"]
): Stream<Environment, Failure, Value> {
  return Object.freeze({ open }) as Stream<Environment, Failure, Value>
}

/** @internal Shared with `stream-signal.ts`. */
export function cursor<Value>(
  next: (context?: EffectContext) => Promise<IteratorResult<Value>>,
  close: () => Promise<void> = async () => undefined
): StreamCursor<Value> {
  return Object.freeze({
    next(context?: EffectContext) {
      const pulled = next(context)
      // Each layer of a stream counts, so a long chain or a filter that skips
      // many values is seen to make progress within its turn.
      void pulled.then(countStep, countStep)
      return pulled
    },
    close: onceAsync(close),
  })
}

function transform<Environment, Failure, Value, Result>(
  source: Stream<Environment, Failure, Value>,
  next: (
    source: StreamCursor<Value>,
    context: EffectContext
  ) => Promise<IteratorResult<Result>>
): Stream<Environment, Failure, Result> {
  return makeStream(async (environment, context) => {
    const sourceCursor = await source.open(environment, context)
    return cursor(
      (pull = context) => next(sourceCursor, pull),
      sourceCursor.close
    )
  })
}

// A cursor opened during a pull, with what that pull holds for it.
type OwnedCursor<Value> = Readonly<{
  cursor: StreamCursor<Value>
  close: () => Promise<void>
}>

/*
 * Opens a stream during a pull, as `flatMap` opens its inner stream. When
 * the pull has a context of its own, the opening runs in a new execution:
 * stopping the pull stops the opening too, but once the stream is open, what
 * the opening acquired stays until its cursor has closed, and then as long as
 * `context` does. So the cursor's close can still use it.
 */
async function duringPull<Value>(
  context: EffectContext,
  pull: EffectContext,
  open: (context: EffectContext) => Promise<StreamCursor<Value> | undefined>
): Promise<OwnedCursor<Value> | undefined> {
  if (pull === context) {
    const opened = await open(context)
    return opened && { cursor: opened, close: opened.close }
  }
  const execution = createEffectExecution(context, true)
  const unlink = pull.onCancel(() => execution.cancel())
  // While opening, the execution belongs to the pull; afterwards, only the
  // pulls of the branches opened in it do.
  let opening = true
  const forget = runsPullsIn(context, (found) => {
    if (opening) found.push(execution)
    addPullsUnder(execution.context, found)
  })
  let opened: StreamCursor<Value> | undefined
  try {
    opened = await open(execution.context)
    opening = false
  } catch (error) {
    unlink()
    forget()
    return await cleanupThenThrow(error, [
      () => releaseOpening(execution, context),
    ])
  }
  unlink()
  if (opened === undefined) {
    forget()
    await releaseOpening(execution, context)
    return undefined
  }
  const cursor = opened
  return {
    cursor,
    close: () =>
      runCleanups([
        () => cursor.close(),
        () => {
          forget()
          return releaseOpening(execution, context)
        },
      ]),
  }
}

function terminal<Environment, Failure, Value, Result>(
  source: Stream<Environment, Failure, Value>,
  consume: (
    source: StreamCursor<Value>,
    environment: Environment,
    context: EffectContext
  ) => Promise<Result>
): Effect<Environment, Failure, Result> {
  return async (environment, parentContext) => {
    const parent = parentContext ?? createEffectExecution().context
    const execution = createEffectExecution(parent)
    let sourceCursor: StreamCursor<Value> | undefined
    // When the parent is cancelled, it stops waiting for this body and drops
    // what the body throws. It gets the defects of the cleanup from here.
    const registration = registerBodyExit(parent, () =>
      runCleanups([() => sourceCursor?.close(), () => execution.cancel()])
    )
    let completed = false
    let result: Result | undefined
    let failure: { readonly error: unknown } | undefined
    try {
      sourceCursor = await source.open(environment, execution.context)
      result = await consume(sourceCursor, environment, execution.context)
      completed = true
    } catch (error) {
      failure = { error }
    }
    const cleanupDefects = await collectCleanupDefects([
      () => sourceCursor?.close(),
      () => (completed ? execution.close() : execution.cancel()),
    ])
    if (cleanupDefects.length > 0) {
      throw defectWithSuppressed(
        failure === undefined || isEffectExit(failure.error)
          ? cleanupDefects
          : [failure.error, ...cleanupDefects]
      )
    }
    registration.unregister()
    if (failure !== undefined) throw failure.error
    return result as Result
  }
}

async function releaseOpening(
  execution: EffectExecution,
  context: EffectContext
): Promise<void> {
  if (!handOverExecution(execution, context)) await execution.close()
}

/*
 * `zip`, `merge` and `buffer` pull each source in a branch, as native code
 * pulls it in a branch Fiber. The branch's execution holds what opening the
 * source acquired, and its cursor closes in that context. Each pull runs in
 * an execution of its own, a child of the branch's:
 *
 * - Stopping the branch cancels the pull still running, so it never resumes,
 *   and releases what it acquired. Then the cursor closes, while the branch's
 *   context is still live, and what opening acquired is released last. This
 *   is the native order. A pull still acquiring lets the cursor close while
 *   it stops, since the acquisition may be waiting for that close.
 * - What a finished pull acquired moves to the branch and stays until the
 *   branch ends. An execution that acquired nothing serves the next pull.
 * - Stopping a branch stops the pulls of the branches opened under it too,
 *   such as the sides of a nested `zip`, before any cursor closes.
 * - The pull's `onCancel` cleanups may share the source's close, so their
 *   failures are reported with the branch's, not absorbed.
 */
// A branch closes when its source has ended, stops when its consumer is
// done with it, and is cancelled with its parent.
type Settling = "close" | "stop" | "cancel"

type Branch<Value> = {
  readonly cursor: StreamCursor<Value>
  readonly execution: EffectExecution
  // The execution for the current pull, or the next one.
  pull: EffectExecution | undefined
  // Unlinks the branch from its parent.
  readonly detach: () => void
  // How the branch is being settled, once it is.
  settling: Settling | undefined
  // Set by the first settle, which every later one waits for.
  closing: Promise<void> | undefined
  /** The close that a stronger settling asked for. */
  closingAgain: Promise<void> | undefined
}

async function openBranch<Environment, Failure, Value>(
  source: Stream<Environment, Failure, Value>,
  environment: Environment,
  context: EffectContext,
  linkTurn = shareTurn
): Promise<Branch<Value>> {
  // The branch is linked to its parent here, not by createEffectExecution:
  // when the parent is cancelled, the branch settles in the native order,
  // like a branch its consumer stops.
  const execution = createEffectExecution()
  linkTurn(context, execution.context)
  let cancel = (): Promise<void> => execution.cancel()
  const detachCancel = context.onCancel(() => cancel())
  let forget = (): void => undefined
  const detach = (): void => {
    detachCancel()
    forget()
  }
  try {
    const cursor = await source.open(environment, execution.context)
    const branch: Branch<Value> = {
      cursor,
      execution,
      pull: undefined,
      detach,
      settling: undefined,
      closing: undefined,
      closingAgain: undefined,
    }
    forget = runsPullsIn(context, (found) => addBranchPulls(branch, found))
    cancel = () => settleBranch(branch, "cancel")
    return branch
  } catch (error) {
    detach()
    return await cleanupThenThrow(error, [() => execution.cancel()])
  }
}

async function pullBranch<Value>(
  branch: Branch<Value>
): Promise<IteratorResult<Value>> {
  if (branch.pull === undefined || branch.pull.context.cancelled) {
    branch.pull = createEffectExecution(branch.execution.context, true)
  }
  const pull = branch.pull
  try {
    return await branch.cursor.next(pull.context)
  } finally {
    // What a finished pull acquired moves to the branch, and the next pull
    // gets a new execution.
    if (
      branch.pull === pull &&
      !pull.context.cancelled &&
      handOverExecution(pull, branch.execution.context)
    ) {
      branch.pull = undefined
    }
  }
}

// Adds the pulls it knows of to one shared list. Building a list at each
// level instead would copy the deepest pulls once for every level above them.
type AddPulls = (found: EffectExecution[]) => void

// The pulls running in each context: those of the branches opened in it,
// and of the branches opened under those.
const pullsIn = new WeakMap<EffectContext, Set<AddPulls>>()

function runsPullsIn(context: EffectContext, pulls: AddPulls): () => void {
  let entries = pullsIn.get(context)
  if (entries === undefined) {
    entries = new Set()
    pullsIn.set(context, entries)
  }
  entries.add(pulls)
  return (): void => {
    entries.delete(pulls)
  }
}

function addPullsUnder(context: EffectContext, found: EffectExecution[]): void {
  for (const add of pullsIn.get(context) ?? []) add(found)
}

// The branch's pull and those of the branches opened under it.
function addBranchPulls(
  branch: Branch<unknown>,
  found: EffectExecution[]
): void {
  if (branch.pull !== undefined) found.push(branch.pull)
  addPullsUnder(branch.execution.context, found)
}

// Waits for all of the work. The defect that happened first is the primary
// one, whatever the order of the work.
async function settleAll(
  work: ReadonlyArray<Promise<void> | undefined>
): Promise<void> {
  const defects: unknown[] = []
  await Promise.all(
    work.map((step) => step?.catch((error) => void defects.push(error)))
  )
  if (defects.length > 0) throw defectWithSuppressed(defects)
}

async function closeBranch(branch: Branch<unknown>): Promise<void> {
  await settleBranch(branch, "stop")
}

// A branch is settled once: a cancellation from a parent can start it while
// its consumer is closing it too.
function settleBranch(branch: Branch<unknown>, mode: Settling): Promise<void> {
  if (branch.closing === undefined) {
    branch.settling = mode
    branch.closing = runSettleBranch(branch, mode)
  } else if (
    (branch.settling === "close" && mode !== "close") ||
    (branch.settling === "stop" && mode === "cancel")
  ) {
    // A branch closing normally that is then stopped, or one stopping that
    // its parent then cancels, asks its cursor to close again and cancels
    // its execution at once, since the close may be waiting for that notice.
    // A cursor that shares its close waits for it and reports its failure.
    // This close can be the first to start, and then a later one returns
    // before the cursor has closed, so what opening acquired waits for both.
    branch.settling = mode
    branch.closingAgain = branch.cursor.close()
    branch.closing = settleAll([branch.closingAgain, branch.execution.cancel()])
  }
  return branch.closing
}

async function runSettleBranch(
  branch: Branch<unknown>,
  mode: Settling
): Promise<void> {
  // Until the cursor has closed, the branch's scope holds an acquisition, so
  // cancelling the branch meanwhile releases nothing that opening acquired.
  let closed = (): void => undefined
  if (!branch.execution.context.cancelled) {
    void withResourceAcquisition(
      branch.execution.context,
      () =>
        new Promise<void>((resolve) => {
          closed = resolve
        })
    )
  }
  const closeCursor = async (): Promise<void> => {
    try {
      await branch.cursor.close()
    } finally {
      // Its failure is reported by the settling that started it.
      await branch.closingAgain?.catch(() => undefined)
      closed()
    }
  }
  // The parent stays linked until the branch has settled, so its
  // cancellation still reaches a source that is closing.
  try {
    if (mode === "close") {
      await runCleanups([
        closeCursor,
        () => branch.pull?.close(),
        () => branch.execution.close(),
      ])
      return
    }
    // Every pull stops at once, so none resumes while another is stopping.
    const pulls: EffectExecution[] = []
    addBranchPulls(branch, pulls)
    // An acquisition cannot be stopped, and it may wait for the cursor to
    // close, so a pull still acquiring lets the cursor close meanwhile.
    const acquiring = pulls.some(executionAcquiring)
    const stopping = settleAll(pulls.map((pull) => pull.cancel()))
    // A parent's cancellation reaches the branch's execution as it reaches
    // any other, while the cursor closes.
    const closing =
      mode === "stop"
        ? closeCursor
        : () => settleAll([closeCursor(), branch.execution.cancel()])
    const steps: Cleanup[] = acquiring
      ? [() => settleAll([stopping, closing()])]
      : [() => stopping, closing]
    if (mode === "stop") steps.push(() => branch.execution.cancel())
    await runCleanups(steps)
  } finally {
    closed()
    branch.detach()
  }
}

async function closeBranches(
  branches: ReadonlyArray<Branch<unknown>>
): Promise<void> {
  await settleAll(branches.map(closeBranch))
}

// A branch may have ended with a defect that no pull took, because the other
// one stopped the stream first. It is reported with those of the cleanup.
async function closeMergeBranches(
  branches: ReadonlyArray<MergeBranch<unknown>>
): Promise<void> {
  const defects = branches.flatMap(({ settled }) =>
    settled?.kind === "failure" && !isEffectExit(settled.error)
      ? [settled.error]
      : []
  )
  defects.push(
    ...(await collectCleanupDefects([() => closeBranches(branches)]))
  )
  if (defects.length > 0) throw defectWithSuppressed(defects)
}

type MergeSettlement<Value> =
  | Readonly<{ kind: "result"; value: IteratorResult<Value>; turn: number }>
  | Readonly<{ kind: "failure"; error: unknown; turn: number }>

type MergeBranch<Value> = Branch<Value> & {
  pending: Promise<void> | undefined
  settled: MergeSettlement<Value> | undefined
  done: boolean
}

async function openMergeBranch<Environment, Failure, Value>(
  source: Stream<Environment, Failure, Value>,
  environment: Environment,
  context: EffectContext
): Promise<MergeBranch<Value>> {
  const branch = await openBranch(source, environment, context, forkTurn)
  enterTurn(context, currentTurn(branch.execution.context))
  // The same object, not a copy: a parent's cancellation settles the branch
  // that openBranch returned.
  return Object.assign(branch, {
    pending: undefined,
    settled: undefined,
    done: false,
  })
}

// Asks a branch for its next outcome, in the consumer's turn `asked`.
function startMergeDemand<Value>(
  branch: MergeBranch<Value>,
  asked: number
): void {
  if (branch.done || branch.pending !== undefined) return
  const { context } = branch.execution
  enterTurn(context, asked)
  const started = currentTurn(context)
  // An outcome that passed no checkpoint arrived in the consumer's turn.
  const arrived = (): number => {
    const turn = currentTurn(context)
    return turn === started ? asked : turn
  }
  branch.pending = pullBranch(branch).then(
    (value) => {
      branch.settled = { kind: "result", value, turn: arrived() }
    },
    (error: unknown) => {
      branch.settled = { kind: "failure", error, turn: arrived() }
    }
  )
}

// Whether an outcome ends the stream that `zip` makes.
function stops(outcome: MergeSettlement<unknown>): boolean {
  return outcome.kind === "failure" || outcome.value.done === true
}

function awaited<Value>(
  branches: ReadonlyArray<MergeBranch<Value>>
): MergeBranch<Value>[] {
  return branches.filter(
    (branch) => branch.settled === undefined && branch.pending !== undefined
  )
}

async function nextArrival(
  branches: ReadonlyArray<MergeBranch<unknown>>
): Promise<void> {
  await Promise.race(awaited(branches).map((branch) => branch.pending))
}

// Waits for the outcomes that can still arrive in the turn `limit`.
async function awaitArrivals(
  branches: ReadonlyArray<MergeBranch<unknown>>,
  limit: number,
  context: EffectContext
): Promise<void> {
  for (const branch of awaited(branches)) {
    await settlesInTurn(
      branch.execution.context,
      () => branch.settled !== undefined,
      limit,
      context
    )
  }
}

// The branch whose matching outcome arrived in the earliest turn; the first
// of one turn.
function earliestArrival<Value>(
  branches: ReadonlyArray<MergeBranch<Value>>,
  matches: (outcome: MergeSettlement<Value>) => boolean
): MergeBranch<Value> | undefined {
  let earliest: MergeBranch<Value> | undefined
  for (const branch of branches) {
    if (branch.settled === undefined || !matches(branch.settled)) continue
    if (
      earliest?.settled === undefined ||
      branch.settled.turn < earliest.settled.turn
    ) {
      earliest = branch
    }
  }
  return earliest
}

async function closeAll(
  cursors: ReadonlyArray<Pick<StreamCursor<unknown>, "close"> | undefined>
): Promise<void> {
  await settleAll(cursors.map((source) => source?.close()))
}

type Cleanup = () => void | Promise<void>

async function collectCleanupDefects(
  cleanups: ReadonlyArray<Cleanup>
): Promise<unknown[]> {
  const defects: unknown[] = []
  for (const cleanup of cleanups) {
    try {
      await cleanup()
    } catch (error) {
      defects.push(error)
    }
  }
  return defects
}

async function runCleanups(cleanups: ReadonlyArray<Cleanup>): Promise<void> {
  const defects = await collectCleanupDefects(cleanups)
  if (defects.length > 0) throw defectWithSuppressed(defects)
}

/** Whether a body ended with a typed failure or a cancellation, not a defect. */
function isEffectExit(error: unknown): boolean {
  return isTypedFailureSignal(error) || isEffectCancellation(error)
}

async function errorAfterCleanup(
  error: unknown,
  cleanups: ReadonlyArray<Cleanup>
): Promise<unknown> {
  const defects = await collectCleanupDefects(cleanups)
  if (defects.length === 0) return error
  // A cleanup defect takes precedence over a typed failure or a cancellation,
  // which must not be reported as an extra suppressed defect. A defect of the
  // body happened first, so it stays the primary one.
  return isEffectExit(error)
    ? defectWithSuppressed(defects)
    : defectWithSuppressed([error, ...defects])
}

async function cleanupThenThrow(
  error: unknown,
  cleanups: ReadonlyArray<Cleanup>
): Promise<never> {
  throw await errorAfterCleanup(error, cleanups)
}

function onceAsync(action: () => Promise<void>): () => Promise<void> {
  let result: Promise<void> | undefined
  return () => {
    result ??= action()
    return result
  }
}

/** @internal Shared with `stream-signal.ts`. */
export function item<Value>(value: Value): IteratorResult<Value> {
  return { done: false, value }
}

/** @internal Shared with `stream-signal.ts`. */
export function done<Value>(): IteratorResult<Value> {
  return { done: true, value: undefined }
}

/** @internal Shared with `stream-signal.ts`. */
export function deferredSignal(): {
  readonly promise: Promise<void>
  readonly resolve: () => void
} {
  let resolve = (): void => undefined
  const promise = new Promise<void>((done) => {
    resolve = done
  })
  return { promise, resolve }
}
