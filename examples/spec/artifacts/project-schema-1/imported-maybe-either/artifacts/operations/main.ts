import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { maybeSequence as _ssrg_maybe_sequence, eitherSequence as _ssrg_either_sequence, maybeMonoid as _ssrg_maybe_monoid } from "@seseragi/runtime/sum"
import { arrayReducible as _ssrg_array_reducible } from "@seseragi/runtime/array"
import { combine as _ssrg_collection_combine } from "@seseragi/runtime/collection"
const $ssrg$source156 = { file: "project/imported-maybe-either/src/operations.ssrg", line: 5, column: 3, uri: "seseragi://fixture/imported-maybe-either::operations", start: 156, end: 177, function: "gather" };
const $ssrg$source281 = { file: "project/imported-maybe-either/src/operations.ssrg", line: 10, column: 3, uri: "seseragi://fixture/imported-maybe-either::operations", start: 281, end: 303, function: "gatherEither" };
const $ssrg$source386 = { file: "project/imported-maybe-either/src/operations.ssrg", line: 13, column: 3, uri: "seseragi://fixture/imported-maybe-either::operations", start: 386, end: 400, function: "accumulated" };
$ssrg$assertUnicodeVersion("17.0.0")

interface $ssrg$Kind<Args extends readonly unknown[] = readonly unknown[]> { readonly args: Args; readonly type: unknown }
type $ssrg$Invoke<F extends $ssrg$Kind, Args extends readonly unknown[]> = (F & { readonly args: Args })["type"];
type $ssrg$Apply<F extends $ssrg$Kind, Args extends F["args"]> = $ssrg$Invoke<F, Args>;
export const gather = <F extends { readonly args: readonly [unknown]; readonly type: unknown }, A,>(values: $ssrg$Apply<F, readonly [{ readonly tag: "Nothing" } | { readonly tag: "Just"; readonly value: A }]>) => (__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => $ssrg$atSource($ssrg$source156, () => _ssrg_maybe_sequence(__ssrg$evidence$0, values), false)
export const gatherEither = <F extends { readonly args: readonly [unknown]; readonly type: unknown }, E, A,>(values: $ssrg$Apply<F, readonly [{ readonly tag: "Left"; readonly value: E } | { readonly tag: "Right"; readonly value: A }]>) => (__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => $ssrg$atSource($ssrg$source281, () => _ssrg_either_sequence(__ssrg$evidence$0, values), false)
export const accumulated = <A,>(values: ReadonlyArray<{ readonly tag: "Nothing" } | { readonly tag: "Just"; readonly value: A }>) => (__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => $ssrg$atSource($ssrg$source386, () => _ssrg_collection_combine(_ssrg_array_reducible, _ssrg_maybe_monoid<A>(__ssrg$evidence$0), values), false)
