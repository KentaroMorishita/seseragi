import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { index as _ssrg_array_index, get as _ssrg_array_get } from "@seseragi/runtime/array"
import { flatMap as _ssrg_effect_flatMap } from "@seseragi/runtime/effect"
import { println as _ssrg_console_println } from "@seseragi/runtime/console"
import { intShow as _ssrg_show_intShow, maybeShow as _ssrg_show_maybeShow, boolShow as _ssrg_show_boolShow } from "@seseragi/runtime/show"
import { subtract as _ssrg_int_subtract } from "@seseragi/runtime/int"
import { intEq as _ssrg_int_eq_dictionary, maybeEq as _ssrg_maybe_eq_dictionary } from "@seseragi/runtime/equality"
const $ssrg$source176 = { file: "main.ssrg", line: 5, column: 12, uri: "seseragi://artifact/array-index", start: 176, end: 187, function: "read" };
const $ssrg$source216 = { file: "main.ssrg", line: 7, column: 3, uri: "seseragi://artifact/array-index", start: 216, end: 240, function: "main" };
const $ssrg$source226 = { file: "main.ssrg", line: 7, column: 13, uri: "seseragi://artifact/array-index", start: 226, end: 240, function: "main" };
const $ssrg$source243 = { file: "main.ssrg", line: 8, column: 3, uri: "seseragi://artifact/array-index", start: 243, end: 267, function: "main" };
const $ssrg$source253 = { file: "main.ssrg", line: 8, column: 13, uri: "seseragi://artifact/array-index", start: 253, end: 267, function: "main" };
const $ssrg$source270 = { file: "main.ssrg", line: 9, column: 3, uri: "seseragi://artifact/array-index", start: 270, end: 294, function: "main" };
const $ssrg$source280 = { file: "main.ssrg", line: 9, column: 13, uri: "seseragi://artifact/array-index", start: 280, end: 294, function: "main" };
const $ssrg$source297 = { file: "main.ssrg", line: 10, column: 3, uri: "seseragi://artifact/array-index", start: 297, end: 322, function: "main" };
const $ssrg$source307 = { file: "main.ssrg", line: 10, column: 13, uri: "seseragi://artifact/array-index", start: 307, end: 322, function: "main" };
const $ssrg$source319 = { file: "main.ssrg", line: 10, column: 25, uri: "seseragi://artifact/array-index", start: 319, end: 321, function: "main" };
const $ssrg$source325 = { file: "main.ssrg", line: 11, column: 3, uri: "seseragi://artifact/array-index", start: 325, end: 349, function: "main" };
const $ssrg$source335 = { file: "main.ssrg", line: 11, column: 13, uri: "seseragi://artifact/array-index", start: 335, end: 349, function: "main" };
const $ssrg$source352 = { file: "main.ssrg", line: 12, column: 3, uri: "seseragi://artifact/array-index", start: 352, end: 377, function: "main" };
const $ssrg$source362 = { file: "main.ssrg", line: 12, column: 13, uri: "seseragi://artifact/array-index", start: 362, end: 377, function: "main" };
const $ssrg$source380 = { file: "main.ssrg", line: 13, column: 3, uri: "seseragi://artifact/array-index", start: 380, end: 403, function: "main" };
const $ssrg$source390 = { file: "main.ssrg", line: 13, column: 13, uri: "seseragi://artifact/array-index", start: 390, end: 403, function: "main" };
const $ssrg$source406 = { file: "main.ssrg", line: 14, column: 3, uri: "seseragi://artifact/array-index", start: 406, end: 429, function: "main" };
const $ssrg$source416 = { file: "main.ssrg", line: 14, column: 13, uri: "seseragi://artifact/array-index", start: 416, end: 429, function: "main" };
const $ssrg$source422 = { file: "main.ssrg", line: 14, column: 19, uri: "seseragi://artifact/array-index", start: 422, end: 428, function: "main" };
const $ssrg$source432 = { file: "main.ssrg", line: 15, column: 3, uri: "seseragi://artifact/array-index", start: 432, end: 462, function: "main" };
const $ssrg$source442 = { file: "main.ssrg", line: 15, column: 13, uri: "seseragi://artifact/array-index", start: 442, end: 462, function: "main" };
const $ssrg$source448 = { file: "main.ssrg", line: 15, column: 19, uri: "seseragi://artifact/array-index", start: 448, end: 461, function: "main" };
const $ssrg$source465 = { file: "main.ssrg", line: 16, column: 3, uri: "seseragi://artifact/array-index", start: 465, end: 514, function: "main" };
const $ssrg$source475 = { file: "main.ssrg", line: 16, column: 13, uri: "seseragi://artifact/array-index", start: 475, end: 514, function: "main" };
const $ssrg$source481 = { file: "main.ssrg", line: 16, column: 19, uri: "seseragi://artifact/array-index", start: 481, end: 513, function: "main" };
const $ssrg$source494 = { file: "main.ssrg", line: 16, column: 32, uri: "seseragi://artifact/array-index", start: 494, end: 513, function: "main" };
$ssrg$assertUnicodeVersion("17.0.0")

const $ssrg$closedDisplay$0 = (() => { const create = () => _ssrg_show_maybeShow<number>(_ssrg_show_intShow); return (<T,>(make: () => T) => { let value: T | undefined; return (): T => (value ??= make()); })(create); })()
export const pick = <A,>(values: ReadonlyArray<A>) => (offset: number) => _ssrg_array_index(values, offset)
export const main = (_unit: undefined) => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source216, () => _ssrg_console_println($ssrg$atSource($ssrg$source226, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, 0))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source243, () => _ssrg_console_println($ssrg$atSource($ssrg$source253, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, 1))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source270, () => _ssrg_console_println($ssrg$atSource($ssrg$source280, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, 2))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source297, () => _ssrg_console_println($ssrg$atSource($ssrg$source307, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, _ssrg_int_subtract(0, 1, $ssrg$source319)))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source325, () => _ssrg_console_println($ssrg$atSource($ssrg$source335, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, 3))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source352, () => _ssrg_console_println($ssrg$atSource($ssrg$source362, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(values, 99))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source380, () => _ssrg_console_println($ssrg$atSource($ssrg$source390, () => (($ssrg$closedDisplay$0()["show"](_ssrg_array_index(empty, 0))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source406, () => _ssrg_console_println($ssrg$atSource($ssrg$source416, () => (($ssrg$closedDisplay$0()["show"]($ssrg$atSource($ssrg$source422, () => read(1), false))) as string), false)), true), () => _ssrg_effect_flatMap($ssrg$atSource($ssrg$source432, () => _ssrg_console_println($ssrg$atSource($ssrg$source442, () => (($ssrg$closedDisplay$0()["show"]($ssrg$atSource($ssrg$source448, () => pick<number>([7, 8])(1), false))) as string), false)), true), () => $ssrg$atSource($ssrg$source465, () => _ssrg_console_println($ssrg$atSource($ssrg$source475, () => ((_ssrg_show_boolShow["show"]($ssrg$atSource($ssrg$source481, () => _ssrg_maybe_eq_dictionary<number>(_ssrg_int_eq_dictionary)["eq"](_ssrg_array_index(values, 1))($ssrg$atSource($ssrg$source494, () => _ssrg_array_get(1, values), false)), false))) as string), false)), true))))))))))
const values: ReadonlyArray<number> = [10, 20, 30];
const empty: ReadonlyArray<number> = [] as ReadonlyArray<number>;
const read: (argument: number) => { readonly tag: "Nothing" } | { readonly tag: "Just"; readonly value: number } = $ssrg$atSource($ssrg$source176, () => pick<number>(values), false);
