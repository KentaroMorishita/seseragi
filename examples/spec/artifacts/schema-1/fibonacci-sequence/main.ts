import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { subtract as _ssrg_int_subtract, add as _ssrg_int_add } from "@seseragi/runtime/int"
import { intShow as _ssrg_show_intShow } from "@seseragi/runtime/show"
import { collectMap as _ssrg_range_comprehend, inclusive as _ssrg_range_inclusive } from "@seseragi/runtime/range"
const $ssrg$source160 = { file: "main.ssrg", line: 6, column: 13, uri: "seseragi://artifact/fibonacci-sequence", start: 160, end: 173, function: "loop" };
const $ssrg$source181 = { file: "main.ssrg", line: 6, column: 34, uri: "seseragi://artifact/fibonacci-sequence", start: 181, end: 195, function: "loop" };
const $ssrg$source200 = { file: "main.ssrg", line: 8, column: 3, uri: "seseragi://artifact/fibonacci-sequence", start: 200, end: 214, function: "fibonacci" };
const $ssrg$source286 = { file: "main.ssrg", line: 12, column: 17, uri: "seseragi://artifact/fibonacci-sequence", start: 286, end: 301, function: "fibonacciLines" };
const $ssrg$source315 = { file: "main.ssrg", line: 12, column: 46, uri: "seseragi://artifact/fibonacci-sequence", start: 315, end: 321, function: "fibonacciLines" };
$ssrg$assertUnicodeVersion("17.0.0")

const fibonacci = (index: number) => (() => { const loop = (remaining: number) => (current: number) => (next: number): number => { const $ssrg$tail = {}; let $ssrg$tailSlot0: number = remaining; let $ssrg$tailSlot1: number = current; let $ssrg$tailSlot2: number = next; while (true) { const remaining: number = $ssrg$tailSlot0; const current: number = $ssrg$tailSlot1; const next: number = $ssrg$tailSlot2; const $ssrg$result = ((remaining) as number) === 0 ? current : (($ssrg$tailSlot0 = _ssrg_int_subtract(remaining, 1, $ssrg$source160), $ssrg$tailSlot1 = next, $ssrg$tailSlot2 = _ssrg_int_add(current, next, $ssrg$source181), $ssrg$tail) as never); if (($ssrg$result as unknown) === $ssrg$tail) { continue; } return $ssrg$result; } }; return $ssrg$atSource($ssrg$source200, () => loop(index)(0)(1), false); })()
export const fibonacciLines = (unit: undefined) => _ssrg_range_comprehend($ssrg$atSource($ssrg$source315, () => _ssrg_range_inclusive(0, 10), false), (index) => true, (index) => _ssrg_show_intShow["show"](index) + ": " + _ssrg_show_intShow["show"]($ssrg$atSource($ssrg$source286, () => fibonacci(index), false)))
