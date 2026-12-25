import {
  completeWait,
  createEffectExecution,
  type Effect,
  EffectCancellation,
  fail,
  fromEither,
  passCheckpoint,
  reachCheckpoint,
  type Unit,
} from "./effect"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

export type QueueCreateError = Readonly<{
  tag: "NonPositiveCapacity"
  value: number
}>

export type QueueClosed = Readonly<{ tag: "QueueClosed" }>

export function NonPositiveCapacity(value: number): QueueCreateError {
  return Object.freeze({ tag: "NonPositiveCapacity", value })
}

export const QueueClosed: QueueClosed = /* @__PURE__ */ Object.freeze({
  tag: "QueueClosed",
})

const queueBrand: unique symbol = Symbol("seseragi.queue")

export type Queue<Value> = Readonly<{
  readonly [queueBrand]: Value
}>

type WaiterNode<Self> = {
  active: boolean
  prev: Self | undefined
  next: Self | undefined
}

type WaiterList<Node extends WaiterNode<Node>> = {
  head: Node | undefined
  tail: Node | undefined
}

type TakeWaiter<Value> = {
  active: boolean
  detach: () => void
  prev: TakeWaiter<Value> | undefined
  next: TakeWaiter<Value> | undefined
  readonly settle: (result: Either<QueueClosed, Value>) => void
}

type OfferWaiter<Value> = {
  active: boolean
  detach: () => void
  prev: OfferWaiter<Value> | undefined
  next: OfferWaiter<Value> | undefined
  readonly value: Value
  readonly settle: (result: Either<QueueClosed, Unit>) => void
}

type QueueState<Value> = {
  readonly capacity: number
  buffer: (Value | undefined)[]
  bufferHead: number
  bufferSize: number
  readonly takers: WaiterList<TakeWaiter<Value>>
  readonly offerers: WaiterList<OfferWaiter<Value>>
  closed: boolean
}

const queueStates = new WeakMap<object, QueueState<unknown>>()

function stateOf<Value>(queue: Queue<Value>): QueueState<Value> {
  const state = queueStates.get(queue)
  if (state === undefined) {
    throw new TypeError("Queue value does not use the runtime brand")
  }
  return state as QueueState<Value>
}

function createQueue<Value>(capacity: number): Queue<Value> {
  const queue = Object.freeze({}) as Queue<Value>
  queueStates.set(queue, {
    capacity,
    buffer: [],
    bufferHead: 0,
    bufferSize: 0,
    takers: { head: undefined, tail: undefined },
    offerers: { head: undefined, tail: undefined },
    closed: false,
  })
  return queue
}

function pushBuffer<Value>(state: QueueState<Value>, value: Value): void {
  state.buffer.push(value)
  state.bufferSize += 1
}

function shiftBuffer<Value>(state: QueueState<Value>): Value {
  const value = state.buffer[state.bufferHead] as Value
  state.buffer[state.bufferHead] = undefined
  state.bufferHead += 1
  state.bufferSize -= 1
  if (state.bufferSize === 0) {
    state.buffer.length = 0
    state.bufferHead = 0
  } else if (
    state.bufferHead >= 64 &&
    state.bufferHead * 2 >= state.buffer.length
  ) {
    state.buffer = state.buffer.slice(state.bufferHead)
    state.bufferHead = 0
  }
  return value
}

function pushWaiter<Node extends WaiterNode<Node>>(
  list: WaiterList<Node>,
  node: Node
): void {
  node.prev = list.tail
  node.next = undefined
  if (list.tail !== undefined) list.tail.next = node
  else list.head = node
  list.tail = node
}

function unlinkWaiter<Node extends WaiterNode<Node>>(
  list: WaiterList<Node>,
  node: Node
): void {
  const prev = node.prev
  const next = node.next
  if (prev !== undefined) prev.next = next
  else if (list.head === node) list.head = next
  if (next !== undefined) next.prev = prev
  else if (list.tail === node) list.tail = prev
  node.prev = undefined
  node.next = undefined
}

function shiftActive<Node extends WaiterNode<Node>>(
  list: WaiterList<Node>
): Node | undefined {
  while (list.head !== undefined) {
    const node = list.head
    unlinkWaiter(list, node)
    if (node.active) return node
  }
  return undefined
}

function peekActive<Node extends WaiterNode<Node>>(
  list: WaiterList<Node>
): Node | undefined {
  while (list.head !== undefined && !list.head.active) {
    unlinkWaiter(list, list.head)
  }
  return list.head
}

function settleTake<Value>(
  waiter: TakeWaiter<Value>,
  result: Either<QueueClosed, Value>
): void {
  if (!waiter.active) return
  waiter.active = false
  waiter.detach()
  waiter.settle(result)
}

function settleOffer<Value>(
  waiter: OfferWaiter<Value>,
  result: Either<QueueClosed, Unit>
): void {
  if (!waiter.active) return
  waiter.active = false
  waiter.detach()
  waiter.settle(result)
}

function drain<Value>(state: QueueState<Value>): void {
  while (state.bufferSize > 0) {
    const taker = shiftActive(state.takers)
    if (taker === undefined) break
    settleTake(taker, Right(shiftBuffer(state)))
  }

  if (state.closed) {
    let offerer = shiftActive(state.offerers)
    while (offerer !== undefined) {
      settleOffer(offerer, Left(QueueClosed))
      offerer = shiftActive(state.offerers)
    }
    if (state.bufferSize === 0) {
      let taker = shiftActive(state.takers)
      while (taker !== undefined) {
        settleTake(taker, Left(QueueClosed))
        taker = shiftActive(state.takers)
      }
    }
    return
  }

  while (true) {
    const offerer = peekActive(state.offerers)
    if (offerer === undefined) return
    if (state.bufferSize === 0) {
      const taker = shiftActive(state.takers)
      if (taker !== undefined) {
        unlinkWaiter(state.offerers, offerer)
        settleTake(taker, Right(offerer.value))
        settleOffer(offerer, Right(undefined))
        continue
      }
    }
    if (state.bufferSize < state.capacity) {
      unlinkWaiter(state.offerers, offerer)
      pushBuffer(state, offerer.value)
      settleOffer(offerer, Right(undefined))
      continue
    }
    return
  }
}

export function bounded<Value>(
  capacity: number
): Effect<unknown, QueueCreateError, Queue<Value>> {
  return (environment, context) =>
    Number.isSafeInteger(capacity) && capacity > 0
      ? createQueue(capacity)
      : fail(NonPositiveCapacity(capacity))(environment, context)
}

export function unbounded<Value>(
  _unit?: Unit
): Effect<unknown, never, Queue<Value>> {
  return () => createQueue(Number.POSITIVE_INFINITY)
}

export function offer<Value>(
  value: Value,
  queue: Queue<Value>
): Effect<unknown, QueueClosed, Unit> {
  return (environment, context) => {
    const state = stateOf<Value>(queue)
    if (state.closed) {
      return fail(QueueClosed)(
        environment,
        context ?? createEffectExecution().context
      )
    }
    if (state.bufferSize === 0) {
      const taker = shiftActive(state.takers)
      if (taker !== undefined) {
        settleTake(taker, Right(value))
        return undefined
      }
    }
    if (state.bufferSize < state.capacity) {
      pushBuffer(state, value)
      return undefined
    }
    const activeContext = context ?? createEffectExecution().context
    return new Promise<Either<QueueClosed, Unit>>((resolve, reject) => {
      reachCheckpoint(activeContext)
      const waiter: OfferWaiter<Value> = {
        active: true,
        detach: () => undefined,
        prev: undefined,
        next: undefined,
        value,
        settle(result) {
          completeWait(activeContext)
          resolve(result)
        },
      }
      waiter.detach = activeContext.onCancel(() => {
        if (!waiter.active) return
        waiter.active = false
        unlinkWaiter(state.offerers, waiter)
        drain(state)
        reject(new EffectCancellation())
      })
      if (waiter.active) pushWaiter(state.offerers, waiter)
    }).then((result) => {
      passCheckpoint(activeContext)
      return fromEither(result)(environment, activeContext)
    })
  }
}

export function take<Value>(
  queue: Queue<Value>
): Effect<unknown, QueueClosed, Value> {
  return (environment, context) => {
    const state = stateOf<Value>(queue)
    if (state.bufferSize > 0) {
      const value = shiftBuffer(state)
      drain(state)
      return value
    }
    if (state.closed) {
      return fail(QueueClosed)(
        environment,
        context ?? createEffectExecution().context
      )
    }
    const offerer = shiftActive(state.offerers)
    if (offerer !== undefined) {
      settleOffer(offerer, Right(undefined))
      return offerer.value
    }
    const activeContext = context ?? createEffectExecution().context
    return new Promise<Either<QueueClosed, Value>>((resolve, reject) => {
      reachCheckpoint(activeContext)
      const waiter: TakeWaiter<Value> = {
        active: true,
        detach: () => undefined,
        prev: undefined,
        next: undefined,
        settle(result) {
          completeWait(activeContext)
          resolve(result)
        },
      }
      waiter.detach = activeContext.onCancel(() => {
        if (!waiter.active) return
        waiter.active = false
        unlinkWaiter(state.takers, waiter)
        drain(state)
        reject(new EffectCancellation())
      })
      if (waiter.active) pushWaiter(state.takers, waiter)
    }).then((result) => {
      passCheckpoint(activeContext)
      return (fromEither(result) as Effect<unknown, QueueClosed, Value>)(
        environment,
        activeContext
      )
    })
  }
}

export function tryOffer<Value>(
  value: Value,
  queue: Queue<Value>
): Effect<unknown, never, Either<QueueClosed, boolean>> {
  return () => {
    const state = stateOf<Value>(queue)
    if (state.closed) return Left(QueueClosed)
    if (state.bufferSize === 0) {
      const taker = shiftActive(state.takers)
      if (taker !== undefined) {
        settleTake(taker, Right(value))
        return Right(true)
      }
    }
    if (state.bufferSize >= state.capacity) return Right(false)
    pushBuffer(state, value)
    return Right(true)
  }
}

export function tryTake<Value>(
  queue: Queue<Value>
): Effect<unknown, never, Either<QueueClosed, Maybe<Value>>> {
  return () => {
    const state = stateOf<Value>(queue)
    if (state.bufferSize > 0) {
      const value = shiftBuffer(state)
      drain(state)
      return Right(Just(value))
    }
    if (state.closed) return Left(QueueClosed)
    const offerer = shiftActive(state.offerers)
    if (offerer !== undefined) {
      settleOffer(offerer, Right(undefined))
      return Right(Just(offerer.value))
    }
    return Right(Nothing)
  }
}

export function size<Value>(
  queue: Queue<Value>
): Effect<unknown, never, number> {
  return () => stateOf<Value>(queue).bufferSize
}

export function close<Value>(
  queue: Queue<Value>
): Effect<unknown, never, Unit> {
  return () => {
    const state = stateOf<Value>(queue)
    if (!state.closed) {
      state.closed = true
      drain(state)
    }
    return undefined
  }
}
