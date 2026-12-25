import type {
  AnalysisCallable,
  AnalysisDocument,
  AnalysisSymbol,
  SourceRange,
} from "../compiler/types"

export type AnalysisQuery = {
  readonly symbol?: AnalysisSymbol
  readonly type?: string
  readonly callable?: AnalysisCallable
  readonly namedCallable?: AnalysisCallable
  readonly range?: SourceRange
}

export function queryAnalysisAt(
  analysis: AnalysisDocument,
  bytePosition: number
): AnalysisQuery {
  const symbolOccurrence = smallestContaining(
    analysis.symbolOccurrences,
    bytePosition,
    (item) => item.range
  )
  const symbol =
    symbolOccurrence === undefined
      ? undefined
      : analysis.symbols[symbolOccurrence.symbol]
  // `arrays` in `arrays.length` is a module; the type and the callable around it
  // belong to the member.
  if (symbol?.namespace === "module") {
    return { symbol, range: symbolOccurrence?.range }
  }
  const typeOccurrence = smallestContaining(
    analysis.typeOccurrences,
    bytePosition,
    (item) => item.range
  )
  const callableOccurrence = smallestContaining(
    analysis.callableOccurrences,
    bytePosition,
    (item) => item.range
  )
  // The callable that the text itself names: an argument does not answer with
  // the call around it, and an applied name leaves its other parameters open.
  const call =
    symbolOccurrence === undefined
      ? undefined
      : smallestContaining(
          analysis.callableOccurrences.filter(
            (item) =>
              rangeLength(item.range) > rangeLength(symbolOccurrence.range)
          ),
          bytePosition,
          (item) => item.range
        )
  const insideCall =
    typeOccurrence !== undefined &&
    callableOccurrence !== undefined &&
    rangeLength(typeOccurrence.range) < rangeLength(callableOccurrence.range)
  const enclosing = insideCall ? undefined : callableOccurrence?.callable
  const named =
    symbol === undefined
      ? enclosing
      : call?.callable.identity === symbol.identity
        ? call.callable
        : (symbol.callable ??
          (symbol.typeName === undefined ? enclosing : undefined))
  return {
    ...(symbol === undefined ? {} : { symbol }),
    ...(typeOccurrence === undefined ? {} : { type: typeOccurrence.type }),
    ...(callableOccurrence?.callable === undefined &&
    symbol?.callable === undefined
      ? {}
      : { callable: callableOccurrence?.callable ?? symbol?.callable }),
    ...(named === undefined ? {} : { namedCallable: named }),
    ...(symbolOccurrence === undefined && typeOccurrence === undefined
      ? {}
      : { range: symbolOccurrence?.range ?? typeOccurrence?.range }),
  }
}

function smallestContaining<T>(
  items: readonly T[],
  position: number,
  rangeOf: (item: T) => SourceRange
): T | undefined {
  return items
    .filter((item) => contains(rangeOf(item), position))
    .sort(
      (left, right) => rangeLength(rangeOf(left)) - rangeLength(rangeOf(right))
    )[0]
}

function rangeLength(range: SourceRange): number {
  return range.end - range.start
}

function contains(range: SourceRange, position: number): boolean {
  return range.start <= position && position < range.end
}
