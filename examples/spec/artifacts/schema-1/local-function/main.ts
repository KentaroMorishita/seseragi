import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { add as _ssrg_int_add, subtract as _ssrg_int_subtract } from "@seseragi/runtime/int"
const $ssrg$source180 = { file: "main.ssrg", line: 8, column: 7, uri: "seseragi://artifact/local-function", start: 180, end: 202, function: "countdown" };
const $ssrg$source190 = { file: "main.ssrg", line: 8, column: 17, uri: "seseragi://artifact/local-function", start: 190, end: 201, function: "countdown" };
const $ssrg$source229 = { file: "main.ssrg", line: 10, column: 18, uri: "seseragi://artifact/local-function", start: 229, end: 240, function: "countdown" };
const $ssrg$source245 = { file: "main.ssrg", line: 12, column: 3, uri: "seseragi://artifact/local-function", start: 245, end: 256, function: "localFunctionWorks" };
$ssrg$assertUnicodeVersion("17.0.0")

export const localFunctionWorks = (unit: undefined) => (() => { const offset: number = 2; return (() => { const identity = <A,>(value: A) => value; return (() => { const countdown = (current: number): number => { const $ssrg$tail = {}; let $ssrg$tailSlot0: number = current; while (true) { const current: number = $ssrg$tailSlot0; const $ssrg$result = ((current) as number) === 0 ? $ssrg$atSource($ssrg$source180, () => identity<number>(_ssrg_int_add(40, offset, $ssrg$source190)), false) : (($ssrg$tailSlot0 = _ssrg_int_subtract(current, 1, $ssrg$source229), $ssrg$tail) as never); if (($ssrg$result as unknown) === $ssrg$tail) { continue; } return $ssrg$result; } }; return (($ssrg$atSource($ssrg$source245, () => countdown(3), false)) as number) === 42; })(); })(); })()
