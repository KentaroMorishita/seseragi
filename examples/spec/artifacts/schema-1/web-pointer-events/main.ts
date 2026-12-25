import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from "@seseragi/runtime/unicode-version"
import { atSource as $ssrg$atSource } from "@seseragi/runtime/effect"
import { DispatchPreventDefault as _ssrg_html_DispatchPreventDefault, DispatchStopPropagation as _ssrg_html_DispatchStopPropagation, DispatchPreventDefaultAndStop as _ssrg_html_DispatchPreventDefaultAndStop, div as _ssrg_html_div, type MouseEvent as MouseEvent, type EventAction as EventAction, type PointerEvent as PointerEvent, type ScrollEvent as ScrollEvent, type Html as Html } from "@seseragi/runtime/html"
const $ssrg$source195 = { file: "main.ssrg", line: 10, column: 3, uri: "seseragi://artifact/web-pointer-events", start: 195, end: 249, function: "mouseAction" };
const $ssrg$source224 = { file: "main.ssrg", line: 10, column: 32, uri: "seseragi://artifact/web-pointer-events", start: 224, end: 248, function: "mouseAction" };
const $ssrg$source325 = { file: "main.ssrg", line: 13, column: 3, uri: "seseragi://artifact/web-pointer-events", start: 325, end: 385, function: "pointerAction" };
const $ssrg$source355 = { file: "main.ssrg", line: 13, column: 33, uri: "seseragi://artifact/web-pointer-events", start: 355, end: 384, function: "pointerAction" };
const $ssrg$source459 = { file: "main.ssrg", line: 16, column: 3, uri: "seseragi://artifact/web-pointer-events", start: 459, end: 502, function: "scrollAction" };
const $ssrg$source541 = { file: "main.ssrg", line: 19, column: 3, uri: "seseragi://artifact/web-pointer-events", start: 541, end: 887, function: "view" };
$ssrg$assertUnicodeVersion("17.0.0")

export type Action =
  | { readonly tag: "Clicked" }
  | { readonly tag: "MouseButton"; readonly value: number }
  | { readonly tag: "PointerKind"; readonly value: string }
  | { readonly tag: "Scrolled" };
export const Clicked: Action = { tag: "Clicked" } as const;
export const MouseButton = (value: number): Action => ({ tag: "MouseButton", value } as const);
export const PointerKind = (value: string): Action => ({ tag: "PointerKind", value } as const);
export const Scrolled: Action = { tag: "Scrolled" } as const;
const mouseAction = (event: MouseEvent) => $ssrg$atSource($ssrg$source195, () => _ssrg_html_DispatchPreventDefault($ssrg$atSource($ssrg$source224, () => MouseButton((event)["button"]), false)), false)
const pointerAction = (event: PointerEvent) => $ssrg$atSource($ssrg$source325, () => _ssrg_html_DispatchStopPropagation($ssrg$atSource($ssrg$source355, () => PointerKind((event)["pointerType"]), false)), false)
const scrollAction = (event: ScrollEvent) => $ssrg$atSource($ssrg$source459, () => _ssrg_html_DispatchPreventDefaultAndStop(Scrolled), false)
export const view = (_unit: undefined) => $ssrg$atSource($ssrg$source541, () => _ssrg_html_div((<$ssrg_record_type,>($ssrg_record: $ssrg_record_type) => $ssrg_record as $ssrg_record_type & { readonly [K in keyof globalThis.Object as K extends keyof $ssrg_record_type ? never : K]?: never })(({ "onClick": Clicked, "preventClickDefault": true, "stopClickPropagation": true, "onMouseDown": mouseAction, "onMouseUp": mouseAction, "onPointerDown": pointerAction, "onPointerUp": pointerAction, "onDoubleClick": mouseAction, "onContextMenu": mouseAction, "onScroll": scrollAction, "children": "Pointer target" } as const))), false)
