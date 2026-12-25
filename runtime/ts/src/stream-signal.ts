// Streams that read a Signal or write one. They live apart from `stream.ts`
// so that a program that uses streams without Signals does not carry the
// Signal runtime.
import {
  awaitEffectValue,
  type Effect,
  reachCheckpoint,
  settleTurn,
  type Unit,
  unit,
} from "./effect"
import {
  type MutableSignal,
  observeChanges,
  type Signal,
  set as setSignal,
  unsubscribe,
} from "./signal"
import {
  type BufferCapacity,
  cursor,
  type DropStrategy,
  deferredSignal,
  done,
  item,
  makeStream,
  runForEach,
  type SignalStart,
  type Stream,
} from "./stream"

// What a full buffer does with the next value from the Signal.
type Overflow = "wait" | "drop-oldest" | "drop-latest"

/** A full buffer makes the Signal's observer wait, so no value is lost. */
export function fromSignalBuffered<Value>(
  start: SignalStart,
  capacity: BufferCapacity,
  signal: Signal<Value>
): Stream<unknown, never, Value> {
  return fromSignalWith(start, capacity.value, "wait", signal)
}

/** A full buffer drops the oldest waiting value, or the new one. */
export function fromSignalDropping<Value>(
  start: SignalStart,
  strategy: DropStrategy,
  capacity: BufferCapacity,
  signal: Signal<Value>
): Stream<unknown, never, Value> {
  return fromSignalWith(
    start,
    capacity.value,
    strategy.tag === "DropOldest" ? "drop-oldest" : "drop-latest",
    signal
  )
}

/** Keeps only the newest value the consumer has not pulled yet. */
export function fromSignalLatest<Value>(
  start: SignalStart,
  signal: Signal<Value>
): Stream<unknown, never, Value> {
  return fromSignalWith(start, 1, "drop-oldest", signal)
}

/*
 * Opening the stream reads the Signal's current value and registers the
 * observer in one synchronous step, so no transaction can commit in
 * between and be lost. The observer runs once per
 * transaction that changes the Signal and puts the value in the buffer.
 * Closing the stream unsubscribes and lets a waiting observer go on.
 */
function fromSignalWith<Value>(
  start: SignalStart,
  capacity: number,
  overflow: Overflow,
  signal: Signal<Value>
): Stream<unknown, never, Value> {
  return makeStream(async (environment, context) => {
    const values: Value[] = []
    let closed = false
    let arrived = deferredSignal()
    let space = deferredSignal()
    const observer =
      (value: Value): Effect<unknown, never, Unit> =>
      async () => {
        let waited = false
        while (!closed && values.length >= capacity) {
          if (overflow === "drop-latest") return unit
          if (overflow === "drop-oldest") {
            values.shift()
            break
          }
          waited = true
          await space.promise
        }
        if (closed) return unit
        values.push(value)
        arrived.resolve()
        // The consumer that made the space goes on first, to its next
        // checkpoint. The transaction that waited resumes after that.
        if (waited) await settleTurn(() => false)
        return unit
      }
    const { current, subscription } = observeChanges(
      observer,
      signal,
      environment,
      context
    )
    // The buffer holds at least one value, so the snapshot always fits.
    if (start.tag === "EmitCurrent") values.push(current)
    const close = async (): Promise<void> => {
      closed = true
      space.resolve()
      arrived.resolve()
      await unsubscribe(subscription)(environment, context)
    }
    return cursor(async (pull = context) => {
      while (closed || values.length === 0) {
        if (closed) return done()
        arrived = deferredSignal()
        if (pull !== undefined) reachCheckpoint(pull)
        await awaitEffectValue(arrived.promise, pull)
      }
      const value = values.shift() as Value
      const waiting = space
      space = deferredSignal()
      waiting.resolve()
      return item(value)
    }, close)
  })
}

/**
 * Sets each value on `target` in a transaction of its own, in source order,
 * and returns when the source ends. A failure leaves the last value set.
 */
export function runIntoSignal<Environment, Failure, Value>(
  target: MutableSignal<Value>,
  source: Stream<Environment, Failure, Value>
): Effect<Environment, Failure, Unit> {
  return runForEach(
    (value: Value) =>
      setSignal(value, target) as Effect<Environment, Failure, Unit>,
    source
  )
}
