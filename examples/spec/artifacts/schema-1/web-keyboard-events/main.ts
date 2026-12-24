import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { Dispatch as _ssrg_html_Dispatch, IgnoreEvent as _ssrg_html_IgnoreEvent, button as _ssrg_html_button, type KeyboardEvent as KeyboardEvent, type EventAction as EventAction, type Html as Html } from "@seseragi/runtime/html"
import { type Effect as Effect } from "@seseragi/runtime/effect"
const $ssrg$source189 = { file: "main.ssrg", line: 10, column: 3, uri: "seseragi://artifact/web-keyboard-events", start: 189, end: 266, function: "keyAction" };
const $ssrg$source245 = { file: "main.ssrg", line: 10, column: 59, uri: "seseragi://artifact/web-keyboard-events", start: 245, end: 265, function: "keyAction" };
const $ssrg$source363 = { file: "main.ssrg", line: 13, column: 3, uri: "seseragi://artifact/web-keyboard-events", start: 363, end: 383, function: "taskKey" };
const $ssrg$source511 = { file: "main.ssrg", line: 19, column: 3, uri: "seseragi://artifact/web-keyboard-events", start: 511, end: 680, function: "view" };
const $ssrg$source746 = { file: "main.ssrg", line: 29, column: 3, uri: "seseragi://artifact/web-keyboard-events", start: 746, end: 845, function: "taskView" };
const $ssrg$source796 = { file: "main.ssrg", line: 31, column: 16, uri: "seseragi://artifact/web-keyboard-events", start: 796, end: 810, function: "taskView" };
$ssrg$assertUnicodeVersion("17.0.0")

export type Action =
  | { readonly tag: "Focused" }
  | { readonly tag: "Blurred" }
  | { readonly tag: "KeyPressed"; readonly value: string }
  | { readonly tag: "ControlKey" };
export const Focused: Action = { tag: "Focused" } as const;
export const Blurred: Action = { tag: "Blurred" } as const;
export const KeyPressed = (value: string): Action => ({ tag: "KeyPressed", value } as const);
export const ControlKey: Action = { tag: "ControlKey" } as const;
const keyAction = (event: KeyboardEvent) => $ssrg$atSource($ssrg$source189, () => _ssrg_html_Dispatch((event)["controlKey"] ? ControlKey : $ssrg$atSource($ssrg$source245, () => KeyPressed((event)["key"]), false)), false)
const taskKey = (action: Effect<{  }, never, undefined>) => (event: KeyboardEvent) => $ssrg$atSource($ssrg$source363, () => _ssrg_html_Dispatch(action), false)
const ignoreKey = (event: KeyboardEvent) => _ssrg_html_IgnoreEvent
export const view = (_unit: undefined) => $ssrg$atSource($ssrg$source511, () => _ssrg_html_button((<$ssrg_record_type,>($ssrg_record: $ssrg_record_type) => $ssrg_record as $ssrg_record_type & { readonly [K in keyof globalThis.Object as K extends keyof $ssrg_record_type ? never : K]?: never })(({ "id": "keyboard-target", "onFocus": Focused, "onBlur": Blurred, "onKeyDown": keyAction, "onKeyUp": ignoreKey, "children": "Keyboard target" } as const))), false)
export const taskView = (action: Effect<{  }, never, undefined>) => $ssrg$atSource($ssrg$source746, () => _ssrg_html_button((<$ssrg_record_type,>($ssrg_record: $ssrg_record_type) => $ssrg_record as $ssrg_record_type & { readonly [K in keyof globalThis.Object as K extends keyof $ssrg_record_type ? never : K]?: never })(({ "onFocus": action, "onKeyDown": $ssrg$atSource($ssrg$source796, () => taskKey(action), false), "children": "Effect target" } as const))), false)
