import type { RuntimeDictionary } from "./collection"
import {
  boolOrd,
  charOrd,
  compareStringScalars,
  intOrd,
  stringOrd,
} from "./equality"
import type { Ordering } from "./sum"

export type Ord<A> = Readonly<{
  compare: (left: A) => (right: A) => Ordering
}>

function resolveLessOrEqual<A>(
  dictionary: Ord<A> | RuntimeDictionary
): (left: A, right: A) => boolean {
  if (dictionary === intOrd || dictionary === boolOrd) {
    return (left, right) => !((left as number) > (right as number))
  }
  if (dictionary === stringOrd) {
    return (left, right) =>
      compareStringScalars(left as string, right as string) <= 0
  }
  if (dictionary === charOrd) {
    return (left, right) =>
      (left as string).codePointAt(0)! <= (right as string).codePointAt(0)!
  }
  const cmp = (dictionary as Ord<A>).compare
  return (left, right) => cmp(left)(right).tag !== "Greater"
}

/** Bottom-up stable merge sort with O(n log n) comparisons, independent of host sort. */
export function stableSort<A>(
  dictionary: Ord<A> | RuntimeDictionary,
  values: ReadonlyArray<A>
): ReadonlyArray<A> {
  const len = values.length
  if (len <= 1) return values.slice()
  const le = resolveLessOrEqual<A>(dictionary)
  let source = values.slice()
  let target = new Array<A>(len)
  for (let width = 1; width < len; width *= 2) {
    const step = width * 2
    for (let start = 0; start < len; start += step) {
      const middle = start + width
      if (middle >= len) {
        for (let i = start; i < len; i += 1) target[i] = source[i] as A
        continue
      }
      const end = Math.min(start + step, len)
      let left = start
      let right = middle
      let output = start
      while (left < middle && right < end) {
        // Taking the left item on Equal preserves the original order.
        if (le(source[left] as A, source[right] as A)) {
          target[output++] = source[left++] as A
        } else {
          target[output++] = source[right++] as A
        }
      }
      while (left < middle) target[output++] = source[left++] as A
      while (right < end) target[output++] = source[right++] as A
    }
    const swapped = source
    source = target
    target = swapped
  }
  return source
}

export function stableSortBy<A, K>(
  dictionary: Ord<K> | RuntimeDictionary,
  key: (value: A) => K,
  values: ReadonlyArray<A>
): ReadonlyArray<A> {
  const len = values.length
  let sourceKeys = new Array<K>(len)
  for (let i = 0; i < len; i += 1) {
    sourceKeys[i] = key(values[i] as A)
  }
  if (len <= 1) return values.slice()
  const le = resolveLessOrEqual<K>(dictionary)
  let sourceVals = values.slice()
  let targetVals = new Array<A>(len)
  let targetKeys = new Array<K>(len)
  for (let width = 1; width < len; width *= 2) {
    const step = width * 2
    for (let start = 0; start < len; start += step) {
      const middle = start + width
      if (middle >= len) {
        for (let i = start; i < len; i += 1) {
          targetVals[i] = sourceVals[i] as A
          targetKeys[i] = sourceKeys[i] as K
        }
        continue
      }
      const end = Math.min(start + step, len)
      let left = start
      let right = middle
      let output = start
      while (left < middle && right < end) {
        if (le(sourceKeys[left] as K, sourceKeys[right] as K)) {
          targetVals[output] = sourceVals[left] as A
          targetKeys[output] = sourceKeys[left] as K
          left += 1
        } else {
          targetVals[output] = sourceVals[right] as A
          targetKeys[output] = sourceKeys[right] as K
          right += 1
        }
        output += 1
      }
      while (left < middle) {
        targetVals[output] = sourceVals[left] as A
        targetKeys[output] = sourceKeys[left] as K
        left += 1
        output += 1
      }
      while (right < end) {
        targetVals[output] = sourceVals[right] as A
        targetKeys[output] = sourceKeys[right] as K
        right += 1
        output += 1
      }
    }
    const swappedVals = sourceVals
    sourceVals = targetVals
    targetVals = swappedVals
    const swappedKeys = sourceKeys
    sourceKeys = targetKeys
    targetKeys = swappedKeys
  }
  return sourceVals
}
