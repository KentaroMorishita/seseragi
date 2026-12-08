import {
  type Iterable as CollectionIterable,
  isArrayIterable,
  type RuntimeDictionary,
} from "./collection"
import type { Unit } from "./effect"
import { boolEq, charEq, type Eq, intEq, stringEq, unitEq } from "./equality"
import {
  foldHashSeed,
  type Hash,
  type HashSeed,
  mixFoldedHash,
  processHashSeed,
} from "./hash"
import type { Iterator } from "./iterator"
import {
  type Index,
  indexGet,
  indexRemove,
  indexSet,
  indexVacant,
} from "./persistent-index"
import { Just, type Maybe, Nothing } from "./sum"

type Entry<K, V> = Readonly<{
  key: K
  value: V
  hash: number
  previous: number | undefined
  next: number | undefined
}>

type Bucket = number | ReadonlyArray<number>

type State<K, V> = Readonly<{
  seed: HashSeed
  foldedSeed: number
  buckets: Index<Bucket>
  order: Index<Entry<K, V>>
  first: number | undefined
  last: number | undefined
}>

const stateKey = Symbol("Seseragi.Map")

/** Opaque persistent insertion-order map, never a mutable host Map. */
export type Map<K, V> = Readonly<{ [stateKey]: State<K, V> }>

const wrap = <K, V>(state: State<K, V>): Map<K, V> =>
  Object.freeze({ [stateKey]: state })

const emptyWithSeed = <K, V>(seed: HashSeed, foldedSeed?: number): Map<K, V> =>
  wrap({
    seed,
    foldedSeed: foldedSeed ?? foldHashSeed(seed),
    buckets: undefined,
    order: undefined,
    first: undefined,
    last: undefined,
  })

export const empty = <K, V>(_unit?: Unit): Map<K, V> =>
  emptyWithSeed(processHashSeed())

function entryAt<K, V>(state: State<K, V>, id: number): Entry<K, V> {
  const entry = indexGet(state.order, id)
  if (entry === undefined) throw new Error("invalid persistent Map order link")
  return entry
}

const isStrictPrimitiveEq = (eq: unknown): boolean =>
  eq === intEq ||
  eq === stringEq ||
  eq === boolEq ||
  eq === charEq ||
  eq === unitEq

function find<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  key: K,
  hash: number,
  state: State<K, V>
): number | undefined {
  const bucket = indexGet(state.buckets, hash)
  if (bucket === undefined) return undefined
  if (typeof bucket === "number") {
    const existingKey = entryAt(state, bucket).key
    return (
      isStrictPrimitiveEq(eq)
        ? existingKey === key
        : (eq as Eq<K>).eq(existingKey)(key)
    )
      ? bucket
      : undefined
  }
  if (isStrictPrimitiveEq(eq)) {
    for (let index = 0; index < bucket.length; index += 1) {
      const id = bucket[index] as number
      if (entryAt(state, id).key === key) return id
    }
    return undefined
  }
  const eqFn = (eq as Eq<K>).eq
  for (let index = 0; index < bucket.length; index += 1) {
    const id = bucket[index] as number
    if (eqFn(entryAt(state, id).key)(key)) return id
  }
  return undefined
}

/** Append a known-unique key using its cached, already mixed hash. */
function append<K, V>(
  key: K,
  value: V,
  hash: number,
  values: Map<K, V>
): Map<K, V> {
  const state = values[stateKey]
  const id = indexVacant(state.order)
  let order = state.order
  if (state.last !== undefined) {
    const prev = entryAt(state, state.last)
    order = indexSet(order, state.last, {
      key: prev.key,
      value: prev.value,
      hash: prev.hash,
      previous: prev.previous,
      next: id,
    })
  }
  order = indexSet(order, id, {
    key,
    value,
    hash,
    previous: state.last,
    next: undefined,
  })
  const existing = indexGet(state.buckets, hash)
  const bucket: Bucket =
    existing === undefined
      ? id
      : typeof existing === "number"
        ? Object.freeze([existing, id])
        : Object.freeze([...existing, id])
  return wrap({
    seed: state.seed,
    foldedSeed: state.foldedSeed,
    buckets: indexSet(state.buckets, hash, bucket),
    order,
    first: state.first ?? id,
    last: id,
  })
}

function replace<K, V>(id: number, value: V, values: Map<K, V>): Map<K, V> {
  const state = values[stateKey]
  const prev = entryAt(state, id)
  return wrap({
    seed: state.seed,
    foldedSeed: state.foldedSeed,
    buckets: state.buckets,
    order: indexSet(state.order, id, {
      key: prev.key,
      value,
      hash: prev.hash,
      previous: prev.previous,
      next: prev.next,
    }),
    first: state.first,
    last: state.last,
  })
}

export function singleton<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  value: V
): Map<K, V> {
  return insert(eq, hash, key, value, empty())
}

export function get<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  values: Map<K, V>
): Maybe<V> {
  const state = values[stateKey]
  const id = find(
    eq,
    key,
    mixFoldedHash((hash as Hash<K>).hash(key), state.foldedSeed),
    state
  )
  return id === undefined ? Nothing : Just(entryAt(state, id).value)
}

export function containsKey<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  values: Map<K, V>
): boolean {
  const state = values[stateKey]
  return (
    find(
      eq,
      key,
      mixFoldedHash((hash as Hash<K>).hash(key), state.foldedSeed),
      state
    ) !== undefined
  )
}

export function insert<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  value: V,
  values: Map<K, V>
): Map<K, V> {
  const state = values[stateKey]
  const mixed = mixFoldedHash((hash as Hash<K>).hash(key), state.foldedSeed)
  const id = find(eq, key, mixed, state)
  return id === undefined
    ? append(key, value, mixed, values)
    : replace(id, value, values)
}

export function upsert<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  update: (value: Maybe<V>) => V,
  values: Map<K, V>
): Map<K, V> {
  const state = values[stateKey]
  const mixed = mixFoldedHash((hash as Hash<K>).hash(key), state.foldedSeed)
  const id = find(eq, key, mixed, state)
  const value = update(
    id === undefined ? Nothing : Just(entryAt(state, id).value)
  )
  return id === undefined
    ? append(key, value, mixed, values)
    : replace(id, value, values)
}

export function remove<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: K,
  values: Map<K, V>
): Map<K, V> {
  const state = values[stateKey]
  const mixed = mixFoldedHash((hash as Hash<K>).hash(key), state.foldedSeed)
  const id = find(eq, key, mixed, state)
  if (id === undefined) return values
  const entry = entryAt(state, id)
  let order = indexRemove(state.order, id)
  if (entry.previous !== undefined) {
    const prev = entryAt(state, entry.previous)
    order = indexSet(order, entry.previous, {
      key: prev.key,
      value: prev.value,
      hash: prev.hash,
      previous: prev.previous,
      next: entry.next,
    })
  }
  if (entry.next !== undefined) {
    const next = entryAt(state, entry.next)
    order = indexSet(order, entry.next, {
      key: next.key,
      value: next.value,
      hash: next.hash,
      previous: entry.previous,
      next: next.next,
    })
  }
  const existing = indexGet(state.buckets, mixed) as Bucket
  let buckets: Index<Bucket>
  if (typeof existing === "number") {
    buckets = indexRemove(state.buckets, mixed)
  } else {
    const remaining = existing.filter((entryId) => entryId !== id)
    buckets =
      remaining.length === 0
        ? indexRemove(state.buckets, mixed)
        : remaining.length === 1
          ? indexSet(state.buckets, mixed, remaining[0] as number)
          : indexSet(state.buckets, mixed, Object.freeze(remaining))
  }
  return wrap({
    seed: state.seed,
    foldedSeed: state.foldedSeed,
    buckets,
    order,
    first: state.first === id ? entry.next : state.first,
    last: state.last === id ? entry.previous : state.last,
  })
}

function buildMapFromUniqueEntries<K, V>(
  seed: HashSeed,
  foldedSeed: number,
  keys: ReadonlyArray<K>,
  values: ReadonlyArray<V>,
  hashes: ReadonlyArray<number>
): Map<K, V> {
  const count = keys.length
  if (count === 0) return emptyWithSeed(seed, foldedSeed)
  const bucketEntries = new globalThis.Map<number, number | number[]>()
  let order: Index<Entry<K, V>>
  for (let id = 0; id < count; id += 1) {
    const mixed = hashes[id] as number
    const existing = bucketEntries.get(mixed)
    if (existing === undefined) {
      bucketEntries.set(mixed, id)
    } else if (typeof existing === "number") {
      bucketEntries.set(mixed, [existing, id])
    } else {
      existing.push(id)
    }
    order = indexSet(order, id, {
      key: keys[id] as K,
      value: values[id] as V,
      hash: mixed,
      previous: id === 0 ? undefined : id - 1,
      next: id + 1 === count ? undefined : id + 1,
    })
  }
  let buckets: Index<Bucket>
  for (const [mixed, ids] of bucketEntries) {
    buckets = indexSet(
      buckets,
      mixed,
      typeof ids === "number" ? ids : Object.freeze(ids)
    )
  }
  return wrap({
    seed,
    foldedSeed,
    order,
    buckets,
    first: 0,
    last: count - 1,
  })
}

export function fromEntries<C, K, V>(
  iterable: CollectionIterable<C, readonly [K, V]> | RuntimeDictionary,
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  source: C
): Map<K, V> {
  if (isArrayIterable(iterable) && Array.isArray(source)) {
    if (source.length === 0) return empty<K, V>()
    if (isStrictPrimitiveEq(eq)) {
      const seed = processHashSeed()
      const foldedSeed = foldHashSeed(seed)
      const hashFn = (hash as Hash<K>).hash
      const seen = new globalThis.Map<K, number>()
      const outKeys: K[] = []
      const outValues: V[] = []
      const outHashes: number[] = []
      for (let index = 0; index < source.length; index += 1) {
        const entry = source[index] as readonly [K, V]
        const key = entry[0]
        const value = entry[1]
        const mixed = mixFoldedHash(hashFn(key), foldedSeed)
        const existingIndex = seen.get(key)
        if (existingIndex === undefined) {
          seen.set(key, outKeys.length)
          outKeys.push(key)
          outValues.push(value)
          outHashes.push(mixed)
        } else {
          outValues[existingIndex] = value
        }
      }
      return buildMapFromUniqueEntries(
        seed,
        foldedSeed,
        outKeys,
        outValues,
        outHashes
      )
    }
    let result = empty<K, V>()
    for (let index = 0; index < source.length; index += 1) {
      const entry = source[index] as readonly [K, V]
      result = insert(eq, hash, entry[0], entry[1], result)
    }
    return result
  }
  let result = empty<K, V>()
  let iterator = (iterable as CollectionIterable<C, readonly [K, V]>).iterate(
    source
  )
  while (true) {
    const step = iterator.next()
    if (step.tag === "Nothing") return result
    const [[key, value], rest] = step.value
    result = insert(eq, hash, key, value, result)
    iterator = rest
  }
}

/** Internal helper for Set.fromIterable without per-element Set wrapping. */
export function fromKeys<C, K>(
  iterable: CollectionIterable<C, K> | RuntimeDictionary,
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  source: C
): Map<K, Unit> {
  if (isArrayIterable(iterable) && Array.isArray(source)) {
    if (source.length === 0) return empty<K, Unit>()
    if (isStrictPrimitiveEq(eq)) {
      const seed = processHashSeed()
      const foldedSeed = foldHashSeed(seed)
      const hashFn = (hash as Hash<K>).hash
      const seen = new globalThis.Set<K>()
      const outKeys: K[] = []
      const outValues: Unit[] = []
      const outHashes: number[] = []
      for (let index = 0; index < source.length; index += 1) {
        const key = source[index] as K
        const mixed = mixFoldedHash(hashFn(key), foldedSeed)
        if (!seen.has(key)) {
          seen.add(key)
          outKeys.push(key)
          outValues.push(undefined)
          outHashes.push(mixed)
        }
      }
      return buildMapFromUniqueEntries(
        seed,
        foldedSeed,
        outKeys,
        outValues,
        outHashes
      )
    }
    let result = empty<K, Unit>()
    for (let index = 0; index < source.length; index += 1) {
      result = insert(eq, hash, source[index] as K, undefined, result)
    }
    return result
  }
  let result = empty<K, Unit>()
  let iterator = (iterable as CollectionIterable<C, K>).iterate(source)
  while (true) {
    const step = iterator.next()
    if (step.tag === "Nothing") return result
    result = insert(eq, hash, step.value[0], undefined, result)
    iterator = step.value[1]
  }
}

export function filter<K, V>(
  predicate: (key: K) => (value: V) => boolean,
  values: Map<K, V>
): Map<K, V> {
  const sourceState = values[stateKey]
  const selected: Entry<K, V>[] = []
  let cursor = sourceState.first
  while (cursor !== undefined) {
    const entry = entryAt(sourceState, cursor)
    if (predicate(entry.key)(entry.value)) selected.push(entry)
    cursor = entry.next
  }
  // Build collision buckets once, rather than copying an ever-growing bucket
  // per selected entry. filter is linear even when every user hash collides.
  const bucketEntries = new globalThis.Map<number, number[]>()
  let order: Index<Entry<K, V>>
  for (let id = 0; id < selected.length; id += 1) {
    const entry = selected[id] as Entry<K, V>
    const bucket = bucketEntries.get(entry.hash)
    if (bucket === undefined) bucketEntries.set(entry.hash, [id])
    else bucket.push(id)
    order = indexSet(order, id, {
      key: entry.key,
      value: entry.value,
      hash: entry.hash,
      previous: id === 0 ? undefined : id - 1,
      next: id + 1 === selected.length ? undefined : id + 1,
    })
  }
  let buckets: Index<Bucket>
  for (const [hash, ids] of bucketEntries) {
    buckets = indexSet(
      buckets,
      hash,
      ids.length === 1 ? (ids[0] as number) : Object.freeze(ids)
    )
  }
  return wrap({
    seed: sourceState.seed,
    foldedSeed: sourceState.foldedSeed,
    order,
    buckets,
    first: selected.length === 0 ? undefined : 0,
    last: selected.length === 0 ? undefined : selected.length - 1,
  })
}

export function mapValues<K, A, B>(
  f: (value: A) => B,
  values: Map<K, A>
): Map<K, B> {
  const state = values[stateKey]
  let order: Index<Entry<K, B>>
  let id = state.first
  while (id !== undefined) {
    const entry = entryAt(state, id)
    order = indexSet(order, id, {
      key: entry.key,
      value: f(entry.value),
      hash: entry.hash,
      previous: entry.previous,
      next: entry.next,
    })
    id = entry.next
  }
  // Buckets contain only integer addresses, so sharing cannot retain old values.
  return wrap({
    seed: state.seed,
    foldedSeed: state.foldedSeed,
    buckets: state.buckets,
    order,
    first: state.first,
    last: state.last,
  })
}

export function mapKeysWith<K1, K2, V>(
  eq: Eq<K2> | RuntimeDictionary,
  hash: Hash<K2> | RuntimeDictionary,
  resolve: (current: V) => (incoming: V) => V,
  key: (key: K1) => K2,
  values: Map<K1, V>
): Map<K2, V> {
  const sourceState = values[stateKey]
  let result = emptyWithSeed<K2, V>(sourceState.seed, sourceState.foldedSeed)
  let id = sourceState.first
  while (id !== undefined) {
    const entry = entryAt(sourceState, id)
    result = upsert(
      eq,
      hash,
      key(entry.key),
      (current) =>
        current.tag === "Nothing"
          ? entry.value
          : resolve(current.value)(entry.value),
      result
    )
    id = entry.next
  }
  return result
}

export function mergeWith<K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  resolve: (left: V) => (right: V) => V,
  right: Map<K, V>,
  left: Map<K, V>
): Map<K, V> {
  const rightState = right[stateKey]
  let result = left
  let id = rightState.first
  while (id !== undefined) {
    const entry = entryAt(rightState, id)
    result = upsert(
      eq,
      hash,
      entry.key,
      (current) =>
        current.tag === "Nothing"
          ? entry.value
          : resolve(current.value)(entry.value),
      result
    )
    id = entry.next
  }
  return result
}

export const keys = <K, V>(values: Map<K, V>): ReadonlyArray<K> => {
  const state = values[stateKey]
  const out = new Array<K>(state.order?.size ?? 0)
  let id = state.first
  let index = 0
  while (id !== undefined) {
    const entry = entryAt(state, id)
    out[index] = entry.key
    index += 1
    id = entry.next
  }
  return Object.freeze(out)
}

export const values = <K, V>(source: Map<K, V>): ReadonlyArray<V> => {
  const state = source[stateKey]
  const out = new Array<V>(state.order?.size ?? 0)
  let id = state.first
  let index = 0
  while (id !== undefined) {
    const entry = entryAt(state, id)
    out[index] = entry.value
    index += 1
    id = entry.next
  }
  return Object.freeze(out)
}

export const entries = <K, V>(
  values: Map<K, V>
): ReadonlyArray<readonly [K, V]> => {
  const state = values[stateKey]
  const out = new Array<readonly [K, V]>(state.order?.size ?? 0)
  let id = state.first
  let index = 0
  while (id !== undefined) {
    const entry = entryAt(state, id)
    out[index] = Object.freeze([entry.key, entry.value] as const)
    index += 1
    id = entry.next
  }
  return Object.freeze(out)
}

/** Internal helper for allocation-free key predicates (e.g. Set.isSubsetOf). */
export function everyKey<K, V>(
  predicate: (key: K) => boolean,
  values: Map<K, V>
): boolean {
  const state = values[stateKey]
  let id = state.first
  while (id !== undefined) {
    const entry = entryAt(state, id)
    if (!predicate(entry.key)) return false
    id = entry.next
  }
  return true
}

export const size = <K, V>(values: Map<K, V>): number =>
  values[stateKey].order?.size ?? 0
export const isEmpty = <K, V>(values: Map<K, V>): boolean => size(values) === 0

export function iterate<K, V>(values: Map<K, V>): Iterator<readonly [K, V]> {
  const state = values[stateKey]
  const at = (id: number | undefined): Iterator<readonly [K, V]> =>
    Object.freeze({
      next: () => {
        if (id === undefined) return Nothing
        const entry = entryAt(state, id)
        return Just([
          Object.freeze([entry.key, entry.value] as const),
          at(entry.next),
        ] as const)
      },
    })
  return at(state.first)
}

export function reduce<K, V, A>(
  initial: A,
  step: (accumulator: A) => (entry: readonly [K, V]) => A,
  values: Map<K, V>
): A {
  const state = values[stateKey]
  let result = initial
  let id = state.first
  while (id !== undefined) {
    const entry = entryAt(state, id)
    result = step(result)(Object.freeze([entry.key, entry.value] as const))
    id = entry.next
  }
  return result
}

export const mapIterable = /* @__PURE__ */ Object.freeze({ iterate })
export const mapReducible = /* @__PURE__ */ (() =>
  Object.freeze({
    ...mapIterable,
    reduce:
      <A>(initial: A) =>
      <K, V>(step: (accumulator: A) => (entry: readonly [K, V]) => A) =>
      (values: Map<K, V>): A =>
        reduce(initial, step, values),
  }))()
export const mapFunctor = /* @__PURE__ */ Object.freeze({
  map:
    <A, B>(f: (value: A) => B) =>
    <K>(values: Map<K, A>): Map<K, B> =>
      mapValues(f, values),
})

export const mapEq = <K, V>(
  keyEq: Eq<K> | RuntimeDictionary,
  keyHash: Hash<K> | RuntimeDictionary,
  valueEq: Eq<V> | RuntimeDictionary
): Eq<Map<K, V>> =>
  Object.freeze({
    eq:
      (left: Map<K, V>) =>
      (right: Map<K, V>): boolean => {
        if (size(left) !== size(right)) return false
        const leftState = left[stateKey]
        let id = leftState.first
        while (id !== undefined) {
          const entry = entryAt(leftState, id)
          const value = get(keyEq, keyHash, entry.key, right)
          if (
            value.tag === "Nothing" ||
            !(valueEq as Eq<V>).eq(entry.value)(value.value)
          )
            return false
          id = entry.next
        }
        return true
      },
  })
