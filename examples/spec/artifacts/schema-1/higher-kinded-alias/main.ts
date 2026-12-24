import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { Just as _ssrg_maybe_Just, Right as _ssrg_either_Right } from "@seseragi/runtime/sum"
const $ssrg$source288 = { file: "main.ssrg", line: 12, column: 41, uri: "seseragi://artifact/higher-kinded-alias", start: 288, end: 295, function: "optional" };
const $ssrg$source346 = { file: "main.ssrg", line: 13, column: 51, uri: "seseragi://artifact/higher-kinded-alias", start: 346, end: 354, function: "either" };
const $ssrg$source388 = { file: "main.ssrg", line: 14, column: 34, uri: "seseragi://artifact/higher-kinded-alias", start: 388, end: 396, function: "boxed" };
const $ssrg$source481 = { file: "main.ssrg", line: 18, column: 3, uri: "seseragi://artifact/higher-kinded-alias", start: 481, end: 488, function: "runOptional" };
const $ssrg$source586 = { file: "main.ssrg", line: 22, column: 3, uri: "seseragi://artifact/higher-kinded-alias", start: 586, end: 593, function: "runEither" };
$ssrg$assertUnicodeVersion("17.0.0")

interface $ssrg$Kind<Args extends readonly unknown[] = readonly unknown[]> { readonly args: Args; readonly type: unknown }
type $ssrg$Invoke<F extends $ssrg$Kind, Args extends readonly unknown[]> = (F & { readonly args: Args })["type"];
type $ssrg$Apply<F extends $ssrg$Kind, Args extends F["args"]> = $ssrg$Invoke<F, Args>;
export interface $ssrg$kind$Box extends $ssrg$Kind<readonly [unknown]> { readonly type: Box<this["args"][0]> }
export type Box<A> =
  | { readonly tag: "Boxed"; readonly value: A };
export const Boxed = <A>(value: A): Box<A> => ({ tag: "Boxed", value } as const);
export const runOptional = (state: (argument: number) => { readonly tag: "Nothing" } | { readonly tag: "Just"; readonly value: readonly [string, number] }) => $ssrg$atSource($ssrg$source481, () => state(7), false)
export const runEither = (state: (argument: number) => { readonly tag: "Left"; readonly value: string } | { readonly tag: "Right"; readonly value: readonly [string, number] }) => $ssrg$atSource($ssrg$source586, () => state(7), false)
export const optional: { readonly tag: "Nothing" } | { readonly tag: "Just"; readonly value: number } = $ssrg$atSource($ssrg$source288, () => _ssrg_maybe_Just(42), false);
export const either: { readonly tag: "Left"; readonly value: string } | { readonly tag: "Right"; readonly value: number } = $ssrg$atSource($ssrg$source346, () => _ssrg_either_Right(42), false);
export const boxed: Box<number> = $ssrg$atSource($ssrg$source388, () => Boxed<number>(42), false);
