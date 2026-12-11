import { createEffectExecution, type Effect, type Unit } from "./effect"
import type { Iterator } from "./iterator"
import type { List } from "./list"
import type { IntRange } from "./range"
import {
  arrayIterableMarker,
  listIterableMarker,
  rangeIterableMarker,
} from "./sum"

/** Internal marker for the built-in array Reducible dictionary. */
export const arrayReducibleMarker = /* @__PURE__ */ Symbol(
  "Seseragi.ArrayReducible"
)
/** Internal marker for the built-in list Reducible dictionary. */
export const listReducibleMarker = /* @__PURE__ */ Symbol(
  "Seseragi.ListReducible"
)

function hasBuiltInMethod(
  dictionary: unknown,
  marker: symbol,
  method: "iterate" | "reduce"
): boolean {
  if (typeof dictionary !== "object" || dictionary === null) return false
  const marked = dictionary as Record<PropertyKey, unknown>
  const implementation = marked[marker]
  return (
    typeof implementation === "function" && marked[method] === implementation
  )
}

export function isArrayIterable(dictionary: unknown): boolean {
  return hasBuiltInMethod(dictionary, arrayIterableMarker, "iterate")
}

/** Public std/collection size failure shared by concrete sequence operations. */
export type SizeError = Readonly<{ tag: "NonPositiveSize"; value: number }>

export function NonPositiveSize(value: number): SizeError {
  return Object.freeze({ tag: "NonPositiveSize", value })
}

export const sizeErrorEq = /* @__PURE__ */ Object.freeze({
  eq:
    (left: SizeError) =>
    (right: SizeError): boolean =>
      left.value === right.value,
})

export type Reducible<Collection, Element> = Iterable<Collection, Element> &
  Readonly<{
    reduce: <Accumulator>(
      initial: Accumulator
    ) => (
      step: (accumulator: Accumulator) => (value: Element) => Accumulator
    ) => (values: Collection) => Accumulator
  }>

export type Iterable<Collection, Element> = Readonly<{
  iterate: (values: Collection) => Iterator<Element>
}>

/** Pure, explicit control of an Iterable reduction (spec 10.6). */
export type ReduceStep<A> =
  | Readonly<{ tag: "Next"; value: A }>
  | Readonly<{ tag: "Done"; value: A }>

export function Next<A>(value: A): ReduceStep<A> {
  return Object.freeze({ tag: "Next", value })
}

export function Done<A>(value: A): ReduceStep<A> {
  return Object.freeze({ tag: "Done", value })
}

/** Pull only as far as Done, without assuming finiteness or materializing C. */
export function reduceUntil<Collection, Element, Accumulator>(
  dictionary: RuntimeDictionary,
  initial: Accumulator,
  step: (
    accumulator: Accumulator
  ) => (value: Element) => ReduceStep<Accumulator>,
  values: Collection
): Accumulator {
  let accumulator = initial
  if (isArrayIterable(dictionary)) {
    const items = values as unknown as ReadonlyArray<Element>
    for (let index = 0; index < items.length; index += 1) {
      const result = step(accumulator)(items[index] as Element)
      if (result.tag === "Done") return result.value
      accumulator = result.value
    }
    return accumulator
  }
  if (hasBuiltInMethod(dictionary, listIterableMarker, "iterate")) {
    let cursor = values as unknown as List<Element>
    while (cursor.tag === "Cons") {
      const result = step(accumulator)(cursor.head)
      if (result.tag === "Done") return result.value
      accumulator = result.value
      cursor = cursor.tail
    }
    return accumulator
  }
  if (hasBuiltInMethod(dictionary, rangeIterableMarker, "iterate")) {
    const range = values as unknown as IntRange
    if (range.start > range.end) return accumulator
    let current = range.start
    while (range.inclusive ? current <= range.end : current < range.end) {
      const result = step(accumulator)(current as unknown as Element)
      if (result.tag === "Done") return result.value
      accumulator = result.value
      if (current === range.end) break
      current += 1
    }
    return accumulator
  }
  const iterable = dictionary as Iterable<Collection, Element>
  let iterator = iterable.iterate(values)
  while (true) {
    const pulled = iterator.next()
    if (pulled.tag === "Nothing") return accumulator
    const [value, rest] = pulled.value
    const result = step(accumulator)(value)
    if (result.tag === "Done") return result.value
    accumulator = result.value
    iterator = rest
  }
}

/** Erased dictionary parameters emitted after Seseragi evidence checking. */
export type RuntimeDictionary = Readonly<
  Record<string, (...arguments_: any[]) => any>
>

/** Join a reducible collection without depending on its concrete representation. */
export function join<Collection>(
  dictionary: RuntimeDictionary,
  separator: string,
  values: Collection
): string {
  if (hasBuiltInMethod(dictionary, arrayReducibleMarker, "reduce")) {
    const items = values as unknown as ReadonlyArray<string>
    if (
      items.join === Array.prototype.join &&
      items[Symbol.iterator] === Array.prototype[Symbol.iterator]
    ) {
      return items.join(separator)
    }
  }
  if (hasBuiltInMethod(dictionary, listReducibleMarker, "reduce")) {
    let cursor = values as unknown as List<string>
    if (cursor.tag === "Empty") return ""
    const pieces: string[] = []
    while (cursor.tag === "Cons") {
      pieces.push(cursor.head)
      cursor = cursor.tail
    }
    return pieces.join(separator)
  }
  const reducible = dictionary as Reducible<Collection, string>
  const [, result] = reducible.reduce<readonly [boolean, string]>([true, ""])(
    ([first, output]) =>
      (value) =>
        [false, first ? value : `${output}${separator}${value}`] as const
  )(values)
  return result
}

/** Sum a reducible collection using only its selected algebra dictionaries. */
export function sum<Collection, Element>(
  reducibleDictionary: RuntimeDictionary,
  zeroDictionary: RuntimeDictionary,
  addDictionary: RuntimeDictionary,
  values: Collection
): Element {
  const reducible = reducibleDictionary as Reducible<Collection, Element>
  const zero = zeroDictionary as Readonly<{
    zero: (unit: Unit) => Element
  }>
  const add = addDictionary as Readonly<{
    add: (left: Element) => (right: Element) => Element
  }>
  return reducible.reduce(zero.zero(undefined))(add.add)(values)
}

/** Multiply a reducible collection using only its selected algebra dictionaries. */
export function product<Collection, Element>(
  reducibleDictionary: RuntimeDictionary,
  oneDictionary: RuntimeDictionary,
  mulDictionary: RuntimeDictionary,
  values: Collection
): Element {
  const reducible = reducibleDictionary as Reducible<Collection, Element>
  const one = oneDictionary as Readonly<{
    one: (unit: Unit) => Element
  }>
  const mul = mulDictionary as Readonly<{
    mul: (left: Element) => (right: Element) => Element
  }>
  return reducible.reduce(one.one(undefined))(mul.mul)(values)
}

/** Combine a reducible collection using only its selected Monoid dictionary. */
export function combine<Collection, Element>(
  reducibleDictionary: RuntimeDictionary,
  monoidDictionary: RuntimeDictionary,
  values: Collection
): Element {
  const reducible = reducibleDictionary as Reducible<Collection, Element>
  const monoid = monoidDictionary as Readonly<{
    append: (left: Element) => (right: Element) => Element
    empty: (unit: Unit) => Element
  }>
  return reducible.reduce(monoid.empty(undefined))(monoid.append)(values)
}

/** Stop at the first element accepted by the predicate. */
export function any<Collection, Element>(
  dictionary: RuntimeDictionary,
  predicate: (value: Element) => boolean,
  values: Collection
): boolean {
  if (isArrayIterable(dictionary)) {
    const items = values as unknown as ReadonlyArray<Element>
    for (let index = 0; index < items.length; index += 1) {
      if (predicate(items[index] as Element)) return true
    }
    return false
  }
  if (hasBuiltInMethod(dictionary, listIterableMarker, "iterate")) {
    let cursor = values as unknown as List<Element>
    while (cursor.tag === "Cons") {
      if (predicate(cursor.head)) return true
      cursor = cursor.tail
    }
    return false
  }
  if (hasBuiltInMethod(dictionary, rangeIterableMarker, "iterate")) {
    const range = values as unknown as IntRange
    if (range.start > range.end) return false
    let current = range.start
    while (range.inclusive ? current <= range.end : current < range.end) {
      if (predicate(current as unknown as Element)) return true
      if (current === range.end) break
      current += 1
    }
    return false
  }
  const iterable = dictionary as Iterable<Collection, Element>
  let iterator = iterable.iterate(values)
  while (true) {
    const step = iterator.next()
    if (step.tag === "Nothing") return false
    const [value, rest] = step.value
    if (predicate(value)) return true
    iterator = rest
  }
}

/** Stop at the first element rejected by the predicate. */
export function all<Collection, Element>(
  dictionary: RuntimeDictionary,
  predicate: (value: Element) => boolean,
  values: Collection
): boolean {
  if (isArrayIterable(dictionary)) {
    const items = values as unknown as ReadonlyArray<Element>
    for (let index = 0; index < items.length; index += 1) {
      if (!predicate(items[index] as Element)) return false
    }
    return true
  }
  if (hasBuiltInMethod(dictionary, listIterableMarker, "iterate")) {
    let cursor = values as unknown as List<Element>
    while (cursor.tag === "Cons") {
      if (!predicate(cursor.head)) return false
      cursor = cursor.tail
    }
    return true
  }
  if (hasBuiltInMethod(dictionary, rangeIterableMarker, "iterate")) {
    const range = values as unknown as IntRange
    if (range.start > range.end) return true
    let current = range.start
    while (range.inclusive ? current <= range.end : current < range.end) {
      if (!predicate(current as unknown as Element)) return false
      if (current === range.end) break
      current += 1
    }
    return true
  }
  const iterable = dictionary as Iterable<Collection, Element>
  let iterator = iterable.iterate(values)
  while (true) {
    const step = iterator.next()
    if (step.tag === "Nothing") return true
    const [value, rest] = step.value
    if (!predicate(value)) return false
    iterator = rest
  }
}

/** Run one cold Effect at a time in the collection's declared iteration order. */
export function forEach<Collection, Environment, Failure, Element>(
  dictionary: RuntimeDictionary,
  action: (value: Element) => Effect<Environment, Failure, Unit>,
  values: Collection
): Effect<Environment, Failure, Unit> {
  if (isArrayIterable(dictionary)) {
    return async (environment, context) => {
      const activeContext = context ?? createEffectExecution().context
      const items = values as unknown as ReadonlyArray<Element>
      for (let index = 0; index < items.length; index += 1) {
        await action(items[index] as Element)(environment, activeContext)
      }
      return undefined
    }
  }
  if (hasBuiltInMethod(dictionary, listIterableMarker, "iterate")) {
    return async (environment, context) => {
      const activeContext = context ?? createEffectExecution().context
      let cursor = values as unknown as List<Element>
      while (cursor.tag === "Cons") {
        await action(cursor.head)(environment, activeContext)
        cursor = cursor.tail
      }
      return undefined
    }
  }
  if (hasBuiltInMethod(dictionary, rangeIterableMarker, "iterate")) {
    return async (environment, context) => {
      const activeContext = context ?? createEffectExecution().context
      const range = values as unknown as IntRange
      if (range.start > range.end) return undefined
      let current = range.start
      while (range.inclusive ? current <= range.end : current < range.end) {
        await action(current as unknown as Element)(environment, activeContext)
        if (current === range.end) break
        current += 1
      }
      return undefined
    }
  }
  const iterable = dictionary as Iterable<Collection, Element>
  return async (environment, context) => {
    const activeContext = context ?? createEffectExecution().context
    let iterator = iterable.iterate(values)
    while (true) {
      const step = iterator.next()
      if (step.tag === "Nothing") {
        return undefined
      }
      const [value, rest] = step.value
      await action(value)(environment, activeContext)
      iterator = rest
    }
  }
}
