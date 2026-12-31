import { toScalarText } from "./scalar-text"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"
import { type File, wrapFile } from "./web-file"

const HTML_NODE = Symbol("seseragi.html")
const STYLE = Symbol("seseragi.style")
const TAG = Symbol("seseragi.html.tag")
const ATTRIBUTE = Symbol("seseragi.html.attribute")
const WEB_URL = Symbol("seseragi.html.web-url")
const ELEMENT_REF = Symbol("seseragi.html.element-ref")

type PhantomAction<Action> = {
  readonly __action?: Action
}

type TextNode<Action> = PhantomAction<Action> &
  Readonly<{
    readonly [HTML_NODE]: "text"
    readonly value: string
  }>

type FragmentNode<Action> = PhantomAction<Action> &
  Readonly<{
    readonly [HTML_NODE]: "fragment"
    readonly children: ReadonlyArray<Html<Action>>
  }>

type ElementNode<Action> = PhantomAction<Action> &
  Readonly<{
    readonly [HTML_NODE]: "element"
    readonly namespace: "html" | "svg"
    readonly tag: string
    readonly props: Readonly<Record<string, unknown>>
    readonly children: ReadonlyArray<Html<Action>>
    readonly voidElement: boolean
  }>

/** Immutable pure HTML tree. The action parameter is a compile-time phantom. */
export type Html<Action> =
  | TextNode<Action>
  | FragmentNode<Action>
  | ElementNode<Action>

/** Pure logical identity shared by an Html node and its reactive bindings. */
export type ElementRef = Readonly<{
  readonly [ELEMENT_REF]: string
}>

export function elementRef(name: string): ElementRef {
  if (typeof name !== "string" || name.length === 0) {
    throw new TypeError("HTML ElementRef name must be a non-empty string")
  }
  return Object.freeze({ [ELEMENT_REF]: name })
}

/** Runtime-internal identity used by the DOM adapter. */
export function elementRefId(value: ElementRef): string {
  if (!isElementRef(value)) {
    throw new TypeError("HTML ref must be created with html.elementRef")
  }
  return value[ELEMENT_REF]
}

/** Immutable text-input snapshot. It never exposes the host DOM event. */
export type InputEvent = Readonly<{
  readonly value: string
}>

/** Immutable change snapshot; checked is present only for checkbox/radio. */
export type ChangeEvent = Readonly<{
  readonly value: string
  readonly checked: Maybe<boolean>
}>

/** Immutable file-input snapshot. It retains only opaque File handles. */
export type FileChangeEvent = Readonly<{
  readonly files: ReadonlyArray<File>
}>

/** Immutable keyboard snapshot. It never retains the host DOM event. */
export type KeyboardEvent = Readonly<{
  readonly key: string
  readonly code: string
  readonly repeat: boolean
  readonly altKey: boolean
  readonly controlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
}>

export type MouseEvent = Readonly<{
  readonly button: number
  readonly clientX: number
  readonly clientY: number
  readonly altKey: boolean
  readonly controlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
}>

export type PointerEvent = Readonly<{
  readonly pointerId: number
  readonly pointerType: string
  readonly isPrimary: boolean
  /** Active pointers in this mount after applying the current lifecycle edge. */
  readonly activePointerCount: number
  readonly button: number
  readonly clientX: number
  readonly clientY: number
  readonly pressure: number
  readonly altKey: boolean
  readonly controlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
}>

/** Immutable wheel snapshot. It never retains the host DOM event. */
export type WheelEvent = Readonly<{
  readonly deltaX: number
  readonly deltaY: number
  readonly deltaZ: number
  readonly deltaMode: number
  readonly clientX: number
  readonly clientY: number
  readonly altKey: boolean
  readonly controlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
}>

export type ScrollEvent = Readonly<{
  readonly scrollLeft: number
  readonly scrollTop: number
}>

export type EventAction<Action> =
  | Readonly<{ readonly tag: "IgnoreEvent" }>
  | Readonly<{ readonly tag: "Dispatch"; readonly value: Action }>
  | Readonly<{
      readonly tag: "DispatchPreventDefault"
      readonly value: Action
    }>
  | Readonly<{
      readonly tag: "DispatchStopPropagation"
      readonly value: Action
    }>
  | Readonly<{
      readonly tag: "DispatchPreventDefaultAndStop"
      readonly value: Action
    }>

type EventControl = Readonly<{
  readonly event: PointerEvent
  readonly pointerControl?: "capture" | "release"
  readonly suppressCompatibilityClick?: true
}>

const eventControls = new WeakMap<object, EventControl>()

export const IgnoreEvent: EventAction<never> = /* @__PURE__ */ Object.freeze({
  tag: "IgnoreEvent",
})
export const Dispatch = <Action>(value: Action): EventAction<Action> =>
  Object.freeze({ tag: "Dispatch", value })
export const DispatchPreventDefault = <Action>(
  value: Action
): EventAction<Action> =>
  Object.freeze({ tag: "DispatchPreventDefault", value })
export const DispatchStopPropagation = <Action>(
  value: Action
): EventAction<Action> =>
  Object.freeze({ tag: "DispatchStopPropagation", value })
export const DispatchPreventDefaultAndStop = <Action>(
  value: Action
): EventAction<Action> =>
  Object.freeze({ tag: "DispatchPreventDefaultAndStop", value })

/** Capture this pointer on the logical event current target during dispatch. */
export function capturePointer<Action>(
  event: PointerEvent,
  action: EventAction<Action>
): EventAction<Action> {
  return controlEvent(event, action, { pointerControl: "capture" })
}

/** Release this pointer from the logical event current target during dispatch. */
export function releasePointer<Action>(
  event: PointerEvent,
  action: EventAction<Action>
): EventAction<Action> {
  return controlEvent(event, action, { pointerControl: "release" })
}

/** Suppress the compatibility click produced after this pointer lifecycle. */
export function suppressCompatibilityClick<Action>(
  event: PointerEvent,
  action: EventAction<Action>
): EventAction<Action> {
  return controlEvent(event, action, { suppressCompatibilityClick: true })
}

function controlEvent<Action>(
  event: PointerEvent,
  action: EventAction<Action>,
  control: Readonly<{
    readonly pointerControl?: "capture" | "release"
    readonly suppressCompatibilityClick?: true
  }>
): EventAction<Action> {
  if (typeof action !== "object" || action === null) {
    throw new TypeError("DOM event controls require html.EventAction")
  }
  eventTargetInt("pointerId", event)
  const previous = eventControls.get(action)
  if (previous !== undefined && previous.event !== event) {
    throw new TypeError("DOM event controls must use one PointerEvent snapshot")
  }
  const controlled = Object.freeze({ ...action }) as EventAction<Action>
  eventControls.set(controlled, {
    ...previous,
    event,
    ...control,
  })
  return controlled
}

/** Where an `a` element opens its link (spec 13.3). */
export type LinkTarget =
  | Readonly<{ readonly tag: "SameContext" }>
  | Readonly<{ readonly tag: "NewContext" }>

export const SameContext: LinkTarget = /* @__PURE__ */ Object.freeze({
  tag: "SameContext",
})
export const NewContext: LinkTarget = /* @__PURE__ */ Object.freeze({
  tag: "NewContext",
})

export type HtmlBuildError =
  | Readonly<{ readonly tag: "InvalidTagName"; readonly value: string }>
  | Readonly<{ readonly tag: "InvalidAttributeName"; readonly value: string }>
  | Readonly<{ readonly tag: "ReservedAttributeName"; readonly value: string }>
  | Readonly<{ readonly tag: "UnsafeWebUrlScheme"; readonly value: string }>

export const InvalidTagName = (value: string): HtmlBuildError =>
  Object.freeze({ tag: "InvalidTagName", value })
export const InvalidAttributeName = (value: string): HtmlBuildError =>
  Object.freeze({ tag: "InvalidAttributeName", value })
export const ReservedAttributeName = (value: string): HtmlBuildError =>
  Object.freeze({ tag: "ReservedAttributeName", value })
export const UnsafeWebUrlScheme = (value: string): HtmlBuildError =>
  Object.freeze({ tag: "UnsafeWebUrlScheme", value })

export type Tag = Readonly<{
  readonly [TAG]: true
  readonly name: string
}>

export type Attribute = Readonly<{
  readonly [ATTRIBUTE]: true
  readonly name: string
  readonly value: string
}>

/** Opaque URL accepted by the standard Web UI security contract. */
export type WebUrl = Readonly<{
  readonly [WEB_URL]: true
  readonly value: string
}>

export type DomEventHandler<Action> =
  | Readonly<{
      readonly kind: "click"
      readonly message: Action
      readonly preventDefault: boolean
      readonly stopPropagation: boolean
    }>
  | Readonly<{ readonly kind: "focus"; readonly message: Action }>
  | Readonly<{ readonly kind: "blur"; readonly message: Action }>
  | Readonly<{
      readonly kind: "keydown"
      readonly map: (event: KeyboardEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind: "keyup"
      readonly map: (event: KeyboardEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind: "mousedown" | "mouseup" | "dblclick" | "contextmenu"
      readonly map: (event: MouseEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind:
        | "pointerdown"
        | "pointermove"
        | "pointerup"
        | "pointercancel"
      readonly map: (event: PointerEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind: "wheel"
      readonly map: (event: WheelEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind: "scroll"
      readonly map: (event: ScrollEvent) => EventAction<Action>
    }>
  | Readonly<{
      readonly kind: "input"
      readonly map: (event: InputEvent) => Action
    }>
  | Readonly<{
      readonly kind: "change"
      readonly map: (event: ChangeEvent) => Action
    }>
  | Readonly<{
      readonly kind: "file-change"
      readonly map: (event: FileChangeEvent) => Action
    }>
  | Readonly<{ readonly kind: "submit"; readonly message: Action }>

export type DomEventResolution<Action> =
  | Readonly<{
      readonly kind: "ignore"
      readonly preventDefault: false
      readonly stopPropagation: false
      readonly pointerControl?: "capture" | "release"
      readonly suppressCompatibilityClick?: true
    }>
  | Readonly<{
      readonly kind: "dispatch"
      readonly action: Action
      readonly preventDefault: boolean
      readonly stopPropagation: boolean
      readonly pointerControl?: "capture" | "release"
      readonly suppressCompatibilityClick?: true
    }>

export type DomEventContext = Readonly<{
  readonly activePointerCount?: number
}>

export type DomRender<Action> = Readonly<{
  readonly html: string
  readonly eventHandlers: ReadonlyMap<string, DomEventHandler<Action>>
}>

/** Immutable serialized inline style created from a checked Seseragi record. */
export type Style = Readonly<{
  readonly [STYLE]: true
  readonly cssText: string
}>

export function style(declarations: unknown): Style {
  const record = expectRecord(declarations, "HTML style declarations")
  const properties: string[] = []
  for (const [name, value] of Object.entries(record)) {
    if (name === "variables") {
      const variables = expectRecord(value, "HTML style variables")
      for (const [variable, variableValue] of Object.entries(variables)) {
        properties.push(
          `--${camelToKebab(variable)}: ${expectStyleValue(variable, variableValue)}`
        )
      }
      continue
    }
    properties.push(`${camelToKebab(name)}: ${expectStyleValue(name, value)}`)
  }
  return Object.freeze({
    [STYLE]: true as const,
    cssText: properties.join("; "),
  })
}

export function customTag(name: string): Either<HtmlBuildError, Tag> {
  if (!/^[a-z][a-z0-9-]*$/.test(name) || !name.includes("-")) {
    return Left(InvalidTagName(name))
  }
  return Right(Object.freeze({ [TAG]: true as const, name }))
}

const RESERVED_CUSTOM_ATTRIBUTE_NAMES = new Set([
  "alt",
  "attributes",
  "autocomplete",
  "autofocus",
  "buttontype",
  "checked",
  "children",
  "class",
  "classname",
  "cols",
  "colspan",
  "contenteditable",
  "dir",
  "disabled",
  "download",
  "draggable",
  "for",
  "height",
  "hidden",
  "htmlfor",
  "href",
  "id",
  "inputtype",
  "key",
  "lang",
  "loading",
  "max",
  "media",
  "min",
  "mimetype",
  "multiple",
  "name",
  "charset",
  "content",
  "http-equiv",
  "open",
  "pattern",
  "placeholder",
  "readonly",
  "rel",
  "elementref",
  "required",
  "role",
  "rows",
  "rowspan",
  "selected",
  "src",
  "step",
  "style",
  "tabindex",
  "target",
  "title",
  "type",
  "value",
  "width",
])

export function attribute(
  name: string,
  value: string
): Either<HtmlBuildError, Attribute> {
  if (!/^[A-Za-z_:][A-Za-z0-9_.:-]*$/.test(name)) {
    return Left(InvalidAttributeName(name))
  }
  const normalized = name.toLowerCase()
  if (
    (normalized.startsWith("data-") || normalized.startsWith("aria-")) &&
    (name !== normalized || normalized.length <= 5)
  ) {
    return Left(InvalidAttributeName(name))
  }
  if (
    normalized.startsWith("on") ||
    normalized === "data-ssrg" ||
    normalized.startsWith("data-ssrg-") ||
    RESERVED_CUSTOM_ATTRIBUTE_NAMES.has(normalized)
  ) {
    return Left(ReservedAttributeName(name))
  }
  const checked = validateAttributeValue(name, value)
  if (checked.tag === "Left") return checked
  return Right(Object.freeze({ [ATTRIBUTE]: true as const, name, value }))
}

const WEB_URL_BASE = "https://seseragi.invalid/"
const ALLOWED_WEB_URL_PROTOCOLS = new Set([
  "http:",
  "https:",
  "mailto:",
  "tel:",
])

export function parseWebUrl(value: string): Either<HtmlBuildError, WebUrl> {
  if (containsAsciiControl(value)) return Left(UnsafeWebUrlScheme(value))

  let parsed: URL
  try {
    parsed = new URL(value, WEB_URL_BASE)
  } catch {
    return Left(UnsafeWebUrlScheme(value))
  }
  if (
    !ALLOWED_WEB_URL_PROTOCOLS.has(parsed.protocol) ||
    parsed.username !== "" ||
    parsed.password !== ""
  ) {
    return Left(UnsafeWebUrlScheme(value))
  }

  return Right(Object.freeze({ [WEB_URL]: true as const, value }))
}

// Scalar URL attributes share the WebUrl policy at construction and at every
// reactive write. Preserve the accepted spelling; browsers do not entity-decode
// strings passed to setAttribute.
const URL_ATTRIBUTE_NAMES = new Set([
  "action",
  "background",
  "cite",
  "classid",
  "codebase",
  "data",
  "formaction",
  "href",
  "icon",
  "longdesc",
  "manifest",
  "poster",
  "profile",
  "src",
  "usemap",
  "xlink:href",
])

export function validateAttributeValue(
  name: string,
  value: string
): Either<HtmlBuildError, string> {
  const normalized = name.toLowerCase()
  // Raw HTML is outside the safe Html tree contract.
  if (normalized === "srcdoc") return Left(ReservedAttributeName(name))
  if (URL_ATTRIBUTE_NAMES.has(normalized)) {
    const parsed = parseWebUrl(value)
    if (parsed.tag === "Left") return parsed
  }
  return Right(value)
}

function containsAsciiControl(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index)
    if (code <= 0x1f || code === 0x7f) return true
  }
  return false
}

export function text<Action = never>(value: string): Html<Action> {
  return Object.freeze({ [HTML_NODE]: "text", value } as const)
}

export function fragment<Action = never>(children: unknown): Html<Action> {
  return Object.freeze({
    [HTML_NODE]: "fragment",
    children: normalizeChildren<Action>(children),
  } as const)
}

// Seseragi has already checked the action type before lowering. When a
// constructor call has no TypeScript inference site, `never` keeps the pure
// tree safely usable at any checked Html<Action> boundary.
type TagFunction = {
  <Action>(
    props: Readonly<{ onClick: Action }> & Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onSubmit: Action }> & Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onInput: (event: InputEvent) => Action }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onChange: (event: ChangeEvent) => Action }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onFileChange: (event: FileChangeEvent) => Action }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onFocus: Action }> & Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onBlur: Action }> & Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onKeyDown: (event: KeyboardEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onKeyUp: (event: KeyboardEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onMouseDown: (event: MouseEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onMouseUp: (event: MouseEvent) => EventAction<Action> }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onPointerDown: (event: PointerEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onPointerUp: (event: PointerEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onPointerMove: (event: PointerEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onPointerCancel: (event: PointerEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onWheel: (event: WheelEvent) => EventAction<Action> }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onDoubleClick: (event: MouseEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{
      onContextMenu: (event: MouseEvent) => EventAction<Action>
    }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action>(
    props: Readonly<{ onScroll: (event: ScrollEvent) => EventAction<Action> }> &
      Readonly<Record<string, unknown>>
  ): Html<Action>
  <Action = never>(props: unknown): Html<Action>
}

function tag(name: string): TagFunction {
  return <Action>(props: unknown): Html<Action> =>
    element("html", name, props, false)
}

function voidTag(name: string): TagFunction {
  return <Action>(props: unknown): Html<Action> =>
    element("html", name, props, true)
}

export const div = tag("div")
export const span = tag("span")
export const p = tag("p")
export const main = tag("main")
export const section = tag("section")
export const h1 = tag("h1")
export const h2 = tag("h2")
export const html = tag("html")
export const head = tag("head")
export const body = tag("body")
export const title = tag("title")
export const meta = voidTag("meta")
export const link = voidTag("link")
export const header = tag("header")
export const footer = tag("footer")
export const nav = tag("nav")
export const article = tag("article")
export const aside = tag("aside")
export const h3 = tag("h3")
export const h4 = tag("h4")
export const h5 = tag("h5")
export const h6 = tag("h6")
export const strong = tag("strong")
export const em = tag("em")
export const small = tag("small")
export const code = tag("code")
export const pre = tag("pre")
export const blockquote = tag("blockquote")
export const ul = tag("ul")
export const ol = tag("ol")
export const li = tag("li")
export const br = voidTag("br")
export const hr = voidTag("hr")
export const a = tag("a")
export const img = voidTag("img")
export const picture = tag("picture")
export const source = voidTag("source")
export const video = tag("video")
export const audio = tag("audio")
export const button = tag("button")
export const form = tag("form")
export const label = tag("label")
export const select = tag("select")
export const option = tag("option")
export const fieldset = tag("fieldset")
export const legend = tag("legend")
export const table = tag("table")
export const thead = tag("thead")
export const tbody = tag("tbody")
export const tfoot = tag("tfoot")
export const tr = tag("tr")
export const th = tag("th")
export const td = tag("td")
export const caption = tag("caption")
export const details = tag("details")
export const summary = tag("summary")
export const dialog = tag("dialog")

export function input<Action = never>(props: unknown): Html<Action> {
  return element("html", "input", props, true)
}

export function textarea<Action = never>(props: unknown): Html<Action> {
  const record = expectProps(props)
  return element(
    "html",
    "textarea",
    { ...record, children: record.value ?? "" },
    false
  )
}

export function custom<Action = never>(
  value: Tag,
  props: unknown
): Html<Action> {
  return element("html", expectTag(value).name, props, false)
}

/** Runtime boundary used only by std/web/svg. */
export function createSvgElement<Action = never>(
  name: string,
  props: unknown
): Html<Action> {
  return element("svg", name, props, false)
}

export function renderToString<Action>(value: Html<Action>): string {
  if (value[HTML_NODE] === "text") return escapeText(value.value)
  const parts: string[] = []
  writeHtmlString(value, parts)
  return parts.join("")
}

function writeHtmlString<Action>(value: Html<Action>, parts: string[]): void {
  switch (value[HTML_NODE]) {
    case "text":
      parts.push(escapeText(value.value))
      return
    case "fragment": {
      const children = value.children
      for (let i = 0; i < children.length; i += 1) {
        writeHtmlString(children[i]!, parts)
      }
      return
    }
    case "element": {
      parts.push(`<${value.tag}`)
      writeAttributes(parts, value.namespace, value.tag, value.props)
      parts.push(">")
      if (value.voidElement) return
      const start = parts.length
      const children = value.children
      for (let i = 0; i < children.length; i += 1) {
        writeHtmlString(children[i]!, parts)
      }
      keepLeadingNewline(value.tag, parts, start)
      parts.push(`</${value.tag}>`)
      return
    }
  }
}

// An HTML parser drops one newline right after these start tags, so contents
// that begin with a newline need one more to survive.
function keepLeadingNewline(tag: string, parts: string[], start: number): void {
  if (tag !== "textarea" && tag !== "pre") return
  for (let i = start; i < parts.length; i += 1) {
    const part = parts[i]!
    if (part === "") continue
    if (part.startsWith("\n")) parts[i] = `\n${part}`
    return
  }
}

export function renderDocument<Action>(value: Html<Action>): string {
  const parts: string[] = ["<!doctype html>"]
  writeHtmlString(value, parts)
  return parts.join("")
}

/** Runtime-internal DOM adapter snapshot. SSR output never includes markers. */
export function renderForDom<Action>(
  value: Html<Action>,
  eventIdPrefix = "",
  markWrittenState = false
): DomRender<Action> {
  const eventHandlers = new Map<string, DomEventHandler<Action>>()
  const elementRefs = new Set<string>()
  const parts: string[] = []
  writeDomNode(
    value,
    parts,
    eventHandlers,
    elementRefs,
    eventIdPrefix,
    markWrittenState
  )
  return Object.freeze({
    html: parts.join(""),
    eventHandlers,
  })
}

function writeDomNode<Action>(
  value: Html<Action>,
  parts: string[],
  eventHandlers: Map<string, DomEventHandler<Action>>,
  elementRefs: Set<string>,
  eventIdPrefix: string,
  markWrittenState: boolean
): void {
  switch (value[HTML_NODE]) {
    case "text":
      parts.push(escapeText(value.value))
      return
    case "fragment": {
      const children = value.children
      for (let i = 0; i < children.length; i += 1) {
        writeDomNode(
          children[i]!,
          parts,
          eventHandlers,
          elementRefs,
          eventIdPrefix,
          markWrittenState
        )
      }
      return
    }
    case "element": {
      const markers = registerDomEvents(
        value.props,
        eventHandlers,
        eventIdPrefix
      )
      parts.push(`<${value.tag}`)
      writeAttributes(
        parts,
        value.namespace,
        value.tag,
        value.props,
        markers,
        registerElementRef(value.props, elementRefs),
        registerDomKey(value.props)
      )
      if (markWrittenState) writeStateMarker(parts, value.tag, value.props)
      parts.push(">")
      if (value.voidElement) return
      const start = parts.length
      const children = value.children
      for (let i = 0; i < children.length; i += 1) {
        writeDomNode(
          children[i]!,
          parts,
          eventHandlers,
          elementRefs,
          eventIdPrefix,
          markWrittenState
        )
      }
      keepLeadingNewline(value.tag, parts, start)
      parts.push(`</${value.tag}>`)
      return
    }
  }
}

/** Names the written state that the HTML does not show, such as False. */
export const DOM_WRITTEN_ATTRIBUTE = "data-ssrg-written"

function writeStateMarker(
  parts: string[],
  tag: string,
  props: Readonly<Record<string, unknown>>
): void {
  let name: string
  switch (tag) {
    case "input":
      if (props.checked !== false) return
      name = "checked"
      break
    case "option":
      if (props.selected !== false) return
      name = "selected"
      break
    case "details":
      if (props.open !== false) return
      name = "open"
      break
    case "textarea":
      if (props.value === undefined) return
      name = "value"
      break
    default:
      return
  }
  parts.push(` ${DOM_WRITTEN_ATTRIBUTE}="${name}"`)
}

function registerDomKey(
  props: Readonly<Record<string, unknown>>
): string | undefined {
  if (!Object.hasOwn(props, "key")) return undefined
  if (typeof props.key !== "string") {
    throw new TypeError("HTML key must be a String")
  }
  return props.key
}

function registerElementRef(
  props: Readonly<Record<string, unknown>>,
  elementRefs: Set<string>
): string | undefined {
  if (!Object.hasOwn(props, "elementRef")) return undefined
  const id = elementRefId(props.elementRef as ElementRef)
  if (elementRefs.has(id)) {
    throw new TypeError("HTML ElementRef may identify only one node per tree")
  }
  elementRefs.add(id)
  return id
}

function registerDomEvents<Action>(
  props: Readonly<Record<string, unknown>>,
  eventHandlers: Map<string, DomEventHandler<Action>>,
  eventIdPrefix: string
): Readonly<Record<string, string>> | undefined {
  let markers: Record<string, string> | undefined
  const register = (
    kind: DomEventHandler<Action>["kind"],
    handler: DomEventHandler<Action>
  ): void => {
    const id = `${eventIdPrefix}${eventHandlers.size}`
    eventHandlers.set(id, Object.freeze(handler))
    if (markers === undefined) markers = {}
    markers[kind] = id
  }
  if (Object.hasOwn(props, "onClick")) {
    register("click", {
      kind: "click",
      message: props.onClick as Action,
      preventDefault: optionalEventControl(
        "preventClickDefault",
        props.preventClickDefault
      ),
      stopPropagation: optionalEventControl(
        "stopClickPropagation",
        props.stopClickPropagation
      ),
    })
  }
  if (Object.hasOwn(props, "onFocus")) {
    register("focus", { kind: "focus", message: props.onFocus as Action })
  }
  if (Object.hasOwn(props, "onBlur")) {
    register("blur", { kind: "blur", message: props.onBlur as Action })
  }
  if (Object.hasOwn(props, "onKeyDown")) {
    register("keydown", {
      kind: "keydown",
      map: expectEventMapper<KeyboardEvent, EventAction<Action>>(
        "onKeyDown",
        props.onKeyDown
      ),
    })
  }
  if (Object.hasOwn(props, "onKeyUp")) {
    register("keyup", {
      kind: "keyup",
      map: expectEventMapper<KeyboardEvent, EventAction<Action>>(
        "onKeyUp",
        props.onKeyUp
      ),
    })
  }
  for (const [prop, kind] of [
    ["onMouseDown", "mousedown"],
    ["onMouseUp", "mouseup"],
    ["onDoubleClick", "dblclick"],
    ["onContextMenu", "contextmenu"],
  ] as const) {
    if (Object.hasOwn(props, prop)) {
      register(kind, {
        kind,
        map: expectEventMapper<MouseEvent, EventAction<Action>>(
          prop,
          props[prop]
        ),
      })
    }
  }
  for (const [prop, kind] of [
    ["onPointerDown", "pointerdown"],
    ["onPointerMove", "pointermove"],
    ["onPointerUp", "pointerup"],
    ["onPointerCancel", "pointercancel"],
  ] as const) {
    if (Object.hasOwn(props, prop)) {
      register(kind, {
        kind,
        map: expectEventMapper<PointerEvent, EventAction<Action>>(
          prop,
          props[prop]
        ),
      })
    }
  }
  if (Object.hasOwn(props, "onWheel")) {
    register("wheel", {
      kind: "wheel",
      map: expectEventMapper<WheelEvent, EventAction<Action>>(
        "onWheel",
        props.onWheel
      ),
    })
  }
  if (Object.hasOwn(props, "onScroll")) {
    register("scroll", {
      kind: "scroll",
      map: expectEventMapper<ScrollEvent, EventAction<Action>>(
        "onScroll",
        props.onScroll
      ),
    })
  }
  if (Object.hasOwn(props, "onInput")) {
    register("input", {
      kind: "input",
      map: expectEventMapper<InputEvent, Action>("onInput", props.onInput),
    })
  }
  if (Object.hasOwn(props, "onChange")) {
    register("change", {
      kind: "change",
      map: expectEventMapper<ChangeEvent, Action>("onChange", props.onChange),
    })
  }
  if (Object.hasOwn(props, "onFileChange")) {
    register("file-change", {
      kind: "file-change",
      map: expectEventMapper<FileChangeEvent, Action>(
        "onFileChange",
        props.onFileChange
      ),
    })
  }
  if (Object.hasOwn(props, "onSubmit")) {
    register("submit", {
      kind: "submit",
      message: props.onSubmit as Action,
    })
  }
  return markers
}

function element<Action>(
  namespace: "html" | "svg",
  name: string,
  value: unknown,
  voidElement: boolean
): Html<Action> {
  const props = expectProps(value)
  if (voidElement && Object.hasOwn(props, "children")) {
    throw new TypeError(`void HTML element ${name} cannot have children`)
  }
  const children = voidElement
    ? (Object.freeze([]) as ReadonlyArray<Html<Action>>)
    : normalizeChildren<Action>(props.children)
  return Object.freeze({
    [HTML_NODE]: "element",
    namespace,
    tag: name,
    props: Object.freeze({ ...props }),
    children,
    voidElement,
  } as const)
}

function normalizeChildren<Action>(
  value: unknown
): ReadonlyArray<Html<Action>> {
  if (value === undefined) return Object.freeze([])
  if (typeof value === "string") return Object.freeze([text<Action>(value)])
  if (isHtml<Action>(value)) return Object.freeze([value])
  if (Array.isArray(value)) {
    if (!value.every((child) => isHtml<Action>(child))) {
      throw new TypeError("HTML child arrays may contain only Html values")
    }
    return Object.freeze([...value]) as ReadonlyArray<Html<Action>>
  }
  if (isList(value)) {
    const children: Html<Action>[] = []
    let cursor: ListValue = value
    while (cursor.tag === "Cons") {
      if (!isHtml<Action>(cursor.head)) {
        throw new TypeError("HTML child lists may contain only Html values")
      }
      children.push(cursor.head)
      cursor = cursor.tail
    }
    return Object.freeze(children)
  }
  throw new TypeError("unsupported HTML children value")
}

const EVENT_MARKER_KINDS = [
  "click",
  "focus",
  "blur",
  "keydown",
  "keyup",
  "mousedown",
  "mouseup",
  "pointerdown",
  "pointermove",
  "pointerup",
  "pointercancel",
  "wheel",
  "dblclick",
  "contextmenu",
  "scroll",
  "input",
  "change",
  "file-change",
  "submit",
] as const

const SVG_STRING_ATTRIBUTES = [
  ["viewBox", "viewBox"],
  ["preserveAspectRatio", "preserveAspectRatio"],
  ["transform", "transform"],
  ["d", "d"],
  ["points", "points"],
  ["fill", "fill"],
  ["stroke", "stroke"],
  ["strokeWidth", "stroke-width"],
  ["strokeLinecap", "stroke-linecap"],
  ["strokeLinejoin", "stroke-linejoin"],
  ["strokeDasharray", "stroke-dasharray"],
  ["textAnchor", "text-anchor"],
  ["dominantBaseline", "dominant-baseline"],
  ["fontSize", "font-size"],
  ["fontWeight", "font-weight"],
  ["letterSpacing", "letter-spacing"],
  ["pointerEvents", "pointer-events"],
] as const

const SVG_NUMBER_ATTRIBUTES = [
  "x",
  "y",
  "x1",
  "y1",
  "x2",
  "y2",
  "cx",
  "cy",
  "r",
  "rx",
  "ry",
  "width",
  "height",
  "opacity",
] as const

function writeAttributes(
  output: string[],
  namespace: "html" | "svg",
  tagName: string,
  props: Readonly<Record<string, unknown>>,
  eventMarkers?: Readonly<Record<string, string>>,
  elementRefMarker?: string,
  keyMarker?: string
): void {
  const usedNames = props.attributes !== undefined ? new Set<string>() : null
  if (elementRefMarker !== undefined) {
    if (usedNames !== null) usedNames.add("data-ssrg-ref")
    output.push(` data-ssrg-ref="${escapeAttribute(elementRefMarker)}"`)
  }
  if (keyMarker !== undefined) {
    if (usedNames !== null) usedNames.add("data-ssrg-key")
    output.push(` data-ssrg-key="${escapeAttribute(keyMarker)}"`)
  }
  stringAttribute(output, usedNames, "id", props.id)
  stringAttribute(output, usedNames, "class", props.class)
  stringAttribute(output, usedNames, "title", props.title)
  booleanAttribute(output, usedNames, "hidden", props.hidden)
  styleAttribute(output, usedNames, props.style)
  stringAttribute(output, usedNames, "role", props.role)
  integerAttribute(output, usedNames, "tabindex", props.tabIndex)
  stringAttribute(output, usedNames, "lang", props.lang)
  stringAttribute(output, usedNames, "dir", props.dir)
  enumeratedBooleanAttribute(output, usedNames, "draggable", props.draggable)
  enumeratedBooleanAttribute(
    output,
    usedNames,
    "contenteditable",
    props.contentEditable
  )
  booleanAttribute(output, usedNames, "inert", props.inert)
  stringAttribute(output, usedNames, "aria-label", props.ariaLabel)
  enumeratedBooleanAttribute(output, usedNames, "aria-busy", props.ariaBusy)
  enumeratedBooleanAttribute(
    output,
    usedNames,
    "aria-expanded",
    props.ariaExpanded
  )
  enumeratedBooleanAttribute(output, usedNames, "aria-hidden", props.ariaHidden)
  enumeratedBooleanAttribute(
    output,
    usedNames,
    "aria-selected",
    props.ariaSelected
  )
  if (eventMarkers !== undefined) {
    for (let i = 0; i < EVENT_MARKER_KINDS.length; i += 1) {
      const kind = EVENT_MARKER_KINDS[i]!
      const id = eventMarkers[kind]
      if (id !== undefined) {
        if (usedNames !== null) usedNames.add(`data-ssrg-event-${kind}`)
        output.push(` data-ssrg-event-${kind}="${id}"`)
      }
    }
  }

  if (namespace === "svg") {
    for (let i = 0; i < SVG_STRING_ATTRIBUTES.length; i += 1) {
      const pair = SVG_STRING_ATTRIBUTES[i]!
      stringAttribute(output, usedNames, pair[1], props[pair[0]])
    }
    for (let i = 0; i < SVG_NUMBER_ATTRIBUTES.length; i += 1) {
      const property = SVG_NUMBER_ATTRIBUTES[i]!
      numberAttribute(output, usedNames, property, props[property])
    }
  }

  switch (tagName) {
    case "button":
      booleanAttribute(output, usedNames, "disabled", props.disabled)
      stringAttribute(output, usedNames, "type", props.buttonType ?? "button")
      stringAttribute(output, usedNames, "name", props.name)
      stringAttribute(output, usedNames, "value", props.value)
      booleanAttribute(output, usedNames, "autofocus", props.autoFocus)
      break
    case "form":
      stringAttribute(output, usedNames, "name", props.name)
      stringAttribute(output, usedNames, "autocomplete", props.autoComplete)
      break
    case "input":
      stringAttribute(output, usedNames, "value", props.value)
      booleanAttribute(output, usedNames, "checked", props.checked)
      stringAttribute(output, usedNames, "name", props.name)
      booleanAttribute(output, usedNames, "disabled", props.disabled)
      booleanAttribute(output, usedNames, "required", props.required)
      booleanAttribute(output, usedNames, "readonly", props.readOnly)
      booleanAttribute(output, usedNames, "multiple", props.multiple)
      stringAttribute(output, usedNames, "placeholder", props.placeholder)
      stringAttribute(output, usedNames, "autocomplete", props.autoComplete)
      booleanAttribute(output, usedNames, "autofocus", props.autoFocus)
      stringAttribute(output, usedNames, "min", props.min)
      stringAttribute(output, usedNames, "max", props.max)
      stringAttribute(output, usedNames, "step", props.step)
      stringAttribute(output, usedNames, "pattern", props.pattern)
      stringAttribute(output, usedNames, "type", props.inputType ?? "text")
      break
    case "textarea":
      stringAttribute(output, usedNames, "name", props.name)
      booleanAttribute(output, usedNames, "disabled", props.disabled)
      booleanAttribute(output, usedNames, "required", props.required)
      booleanAttribute(output, usedNames, "readonly", props.readOnly)
      stringAttribute(output, usedNames, "placeholder", props.placeholder)
      stringAttribute(output, usedNames, "autocomplete", props.autoComplete)
      booleanAttribute(output, usedNames, "autofocus", props.autoFocus)
      integerAttribute(output, usedNames, "rows", props.rows)
      integerAttribute(output, usedNames, "cols", props.cols)
      break
    case "label":
      stringAttribute(output, usedNames, "for", props.htmlFor)
      break
    case "a":
      webUrlAttribute(output, usedNames, "href", props.href)
      linkTargetAttributes(output, usedNames, props.target, props.rel)
      booleanAttribute(output, usedNames, "download", props.download)
      break
    case "img":
      webUrlAttribute(output, usedNames, "src", props.src)
      stringAttribute(output, usedNames, "alt", props.alt)
      integerAttribute(output, usedNames, "width", props.width)
      integerAttribute(output, usedNames, "height", props.height)
      stringAttribute(output, usedNames, "loading", props.loading)
      break
    case "source":
      webUrlAttribute(output, usedNames, "src", props.src)
      stringAttribute(output, usedNames, "media", props.media)
      stringAttribute(output, usedNames, "type", props.mimeType)
      break
    case "video":
      webUrlAttribute(output, usedNames, "src", props.src)
      integerAttribute(output, usedNames, "width", props.width)
      integerAttribute(output, usedNames, "height", props.height)
      break
    case "audio":
      webUrlAttribute(output, usedNames, "src", props.src)
      break
    case "meta":
      stringAttribute(output, usedNames, "charset", props.charSet)
      stringAttribute(output, usedNames, "name", props.name)
      stringAttribute(output, usedNames, "content", props.content)
      stringAttribute(output, usedNames, "http-equiv", props.httpEquiv)
      break
    case "link":
      stringAttribute(output, usedNames, "rel", props.rel)
      webUrlAttribute(output, usedNames, "href", props.href)
      break
    case "select":
      stringAttribute(output, usedNames, "name", props.name)
      stringAttribute(output, usedNames, "value", props.value)
      booleanAttribute(output, usedNames, "disabled", props.disabled)
      booleanAttribute(output, usedNames, "required", props.required)
      booleanAttribute(output, usedNames, "multiple", props.multiple)
      booleanAttribute(output, usedNames, "autofocus", props.autoFocus)
      break
    case "option":
      stringAttribute(output, usedNames, "value", props.value)
      booleanAttribute(output, usedNames, "selected", props.selected)
      booleanAttribute(output, usedNames, "disabled", props.disabled)
      break
    case "th":
    case "td":
      integerAttribute(output, usedNames, "colspan", props.colSpan)
      integerAttribute(output, usedNames, "rowspan", props.rowSpan)
      break
    case "details":
    case "dialog":
      booleanAttribute(output, usedNames, "open", props.open)
      break
  }
  if (usedNames !== null) {
    customAttributes(output, usedNames, props.attributes)
  }
}

export function messageFromDomEvent<Action>(
  handler: DomEventHandler<Action>,
  target: unknown,
  event: unknown = target
): Action {
  const resolution = resolveDomEvent(handler, target, event)
  if (resolution.kind === "ignore") {
    throw new TypeError("ignored DOM events do not contain an Action")
  }
  return resolution.action
}

export function resolveDomEvent<Action>(
  handler: DomEventHandler<Action>,
  target: unknown,
  event: unknown = target,
  context: DomEventContext = {}
): DomEventResolution<Action> {
  switch (handler.kind) {
    case "click":
      return dispatchResolution(
        handler.message,
        handler.preventDefault,
        handler.stopPropagation
      )
    case "focus":
    case "blur":
      return dispatchResolution(handler.message)
    case "submit":
      return dispatchResolution(handler.message, true)
    case "keydown":
    case "keyup":
      return resolveEventAction(handler.map(keyboardEventSnapshot(event)))
    case "mousedown":
    case "mouseup":
    case "dblclick":
    case "contextmenu":
      return resolveEventAction(handler.map(mouseEventSnapshot(event)))
    case "pointerdown":
    case "pointermove":
    case "pointerup":
    case "pointercancel": {
      const snapshot = pointerEventSnapshot(
        event,
        context.activePointerCount ?? 0
      )
      return resolveEventAction(handler.map(snapshot), snapshot)
    }
    case "wheel":
      return resolveEventAction(handler.map(wheelEventSnapshot(event)))
    case "scroll":
      return resolveEventAction(handler.map(scrollEventSnapshot(target)))
    case "input":
      return dispatchResolution(
        handler.map(
          Object.freeze({
            value: toScalarText(eventTargetString("value", target)),
          })
        )
      )
    case "change":
      return dispatchResolution(
        handler.map(
          Object.freeze({
            value: toScalarText(eventTargetString("value", target)),
            checked: changeCheckedSnapshot(target),
          })
        )
      )
    case "file-change":
      return dispatchResolution(
        handler.map(Object.freeze({ files: eventTargetFiles(target) }))
      )
  }
}

function changeCheckedSnapshot(target: unknown): Maybe<boolean> {
  const tag = eventTargetString("tagName", target).toLowerCase()
  if (tag === "input") {
    const type = eventTargetString("type", target).toLowerCase()
    return type === "checkbox" || type === "radio"
      ? Object.freeze(Just(eventTargetBoolean("checked", target)))
      : Nothing
  }
  if (tag === "select" || tag === "textarea") return Nothing
  throw new TypeError(
    "DOM change event target must be input, select, or textarea"
  )
}

function eventTargetFiles(target: unknown): ReadonlyArray<File> {
  if (typeof target !== "object" || target === null || !("files" in target)) {
    return Object.freeze([])
  }
  const files = (target as { readonly files?: FileList | null }).files
  if (files === undefined || files === null) return Object.freeze([])
  return Object.freeze(Array.from(files, wrapFile))
}

function dispatchResolution<Action>(
  action: Action,
  preventDefault = false,
  stopPropagation = false
): DomEventResolution<Action> {
  return Object.freeze({
    kind: "dispatch",
    action,
    preventDefault,
    stopPropagation,
  })
}

function resolveEventAction<Action>(
  value: EventAction<Action>,
  pointerEvent?: PointerEvent
): DomEventResolution<Action> {
  if (typeof value !== "object" || value === null) {
    throw new TypeError("DOM event mappers must return html.EventAction")
  }
  let resolution: DomEventResolution<Action>
  switch (value.tag) {
    case "IgnoreEvent":
      resolution = Object.freeze({
        kind: "ignore",
        preventDefault: false,
        stopPropagation: false,
      })
      break
    case "Dispatch":
      resolution = dispatchResolution(value.value)
      break
    case "DispatchPreventDefault":
      resolution = dispatchResolution(value.value, true)
      break
    case "DispatchStopPropagation":
      resolution = dispatchResolution(value.value, false, true)
      break
    case "DispatchPreventDefaultAndStop":
      resolution = dispatchResolution(value.value, true, true)
      break
    default:
      throw new TypeError("DOM event mapper returned an unknown EventAction")
  }
  const control = eventControls.get(value)
  if (control === undefined) return resolution
  if (pointerEvent === undefined) {
    throw new TypeError("pointer event controls require a pointer handler")
  }
  if (control.event !== pointerEvent) {
    throw new TypeError(
      "pointer event controls must use the current PointerEvent snapshot"
    )
  }
  return Object.freeze({
    ...resolution,
    ...(control.pointerControl === undefined
      ? {}
      : { pointerControl: control.pointerControl }),
    ...(control.suppressCompatibilityClick === true
      ? { suppressCompatibilityClick: true as const }
      : {}),
  })
}

function mouseEventSnapshot(event: unknown): MouseEvent {
  return Object.freeze({
    button: eventTargetInt("button", event),
    clientX: eventTargetNumber("clientX", event),
    clientY: eventTargetNumber("clientY", event),
    ...modifierSnapshot(event),
  })
}

function pointerEventSnapshot(
  event: unknown,
  activePointerCount: number
): PointerEvent {
  return Object.freeze({
    pointerId: eventTargetInt("pointerId", event),
    pointerType: eventTargetString("pointerType", event),
    isPrimary: eventTargetBoolean("isPrimary", event),
    activePointerCount,
    button: eventTargetInt("button", event),
    clientX: eventTargetNumber("clientX", event),
    clientY: eventTargetNumber("clientY", event),
    pressure: eventTargetNumber("pressure", event),
    ...modifierSnapshot(event),
  })
}

function wheelEventSnapshot(event: unknown): WheelEvent {
  return Object.freeze({
    deltaX: eventTargetNumber("deltaX", event),
    deltaY: eventTargetNumber("deltaY", event),
    deltaZ: eventTargetNumber("deltaZ", event),
    deltaMode: eventTargetNumber("deltaMode", event),
    clientX: eventTargetNumber("clientX", event),
    clientY: eventTargetNumber("clientY", event),
    altKey: eventTargetBoolean("altKey", event),
    controlKey: eventTargetBoolean("ctrlKey", event),
    metaKey: eventTargetBoolean("metaKey", event),
    shiftKey: eventTargetBoolean("shiftKey", event),
  })
}

function scrollEventSnapshot(target: unknown): ScrollEvent {
  return Object.freeze({
    scrollLeft: eventTargetNumber("scrollLeft", target),
    scrollTop: eventTargetNumber("scrollTop", target),
  })
}

function modifierSnapshot(event: unknown) {
  return {
    altKey: eventTargetBoolean("altKey", event),
    controlKey: eventTargetBoolean("ctrlKey", event),
    metaKey: eventTargetBoolean("metaKey", event),
    shiftKey: eventTargetBoolean("shiftKey", event),
  } as const
}

function keyboardEventSnapshot(event: unknown): KeyboardEvent {
  return Object.freeze({
    key: toScalarText(eventTargetString("key", event)),
    code: eventTargetString("code", event),
    repeat: eventTargetBoolean("repeat", event),
    altKey: eventTargetBoolean("altKey", event),
    controlKey: eventTargetBoolean("ctrlKey", event),
    metaKey: eventTargetBoolean("metaKey", event),
    shiftKey: eventTargetBoolean("shiftKey", event),
  })
}

export function domEventPreventsDefault(
  handler: DomEventHandler<unknown>
): boolean {
  return (
    handler.kind === "submit" ||
    (handler.kind === "click" && handler.preventDefault)
  )
}

export function domEventStopsPropagation(
  handler: DomEventHandler<unknown>
): boolean {
  return handler.kind === "click" && handler.stopPropagation
}

function styleAttribute(
  output: string[],
  usedNames: Set<string> | null,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add("style")
  if (!isStyle(value)) {
    throw new TypeError("HTML style must be created with html.style")
  }
  output.push(` style="${escapeAttribute(value.cssText)}"`)
}

function stringAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (typeof value !== "string") {
    throw new TypeError(`HTML attribute ${name} must be a string`)
  }
  output.push(` ${name}="${escapeAttribute(value)}"`)
}

/**
 * Writes `target` and `rel` for an `a` element. `NewContext` opens a new
 * browsing context (`target="_blank"`) and adds `noopener` to `rel` when it
 * is missing, so the opened page cannot reach `window.opener` (spec 13.7).
 */
function linkTargetAttributes(
  output: string[],
  usedNames: Set<string> | null,
  target: unknown,
  rel: unknown
): void {
  const newContext = isNewContext(target)
  if (newContext) stringAttribute(output, usedNames, "target", "_blank")
  if (!newContext) {
    stringAttribute(output, usedNames, "rel", rel)
    return
  }
  if (rel !== undefined && typeof rel !== "string") {
    throw new TypeError("HTML attribute rel must be a string")
  }
  stringAttribute(output, usedNames, "rel", withNoopener(rel))
}

function isNewContext(target: unknown): boolean {
  if (target === undefined) return false
  if (typeof target === "object" && target !== null && "tag" in target) {
    if (target.tag === "NewContext") return true
    if (target.tag === "SameContext") return false
  }
  throw new TypeError("HTML link target must be SameContext or NewContext")
}

function withNoopener(rel: string | undefined): string {
  if (rel === undefined) return "noopener"
  const tokens = rel.split(/[\t\n\f\r ]+/).filter((token) => token !== "")
  if (tokens.some((token) => token.toLowerCase() === "noopener")) return rel
  return tokens.length === 0 ? "noopener" : `${rel} noopener`
}

function webUrlAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (!isWebUrl(value)) {
    throw new TypeError(
      `HTML URL attribute ${name} must be created with html.parseWebUrl`
    )
  }
  output.push(` ${name}="${escapeAttribute(value.value)}"`)
}

function booleanAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (value === true) output.push(` ${name}`)
}

function enumeratedBooleanAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (typeof value !== "boolean") {
    throw new TypeError(`HTML attribute ${name} must be a boolean`)
  }
  output.push(` ${name}="${String(value)}"`)
}

function integerAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (typeof value !== "number" || !Number.isSafeInteger(value)) {
    throw new TypeError(`HTML attribute ${name} must be an Int`)
  }
  output.push(` ${name}="${value}"`)
}

function numberAttribute(
  output: string[],
  usedNames: Set<string> | null,
  name: string,
  value: unknown
): void {
  if (value === undefined) return
  if (usedNames !== null) usedNames.add(name.toLowerCase())
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new TypeError(`SVG attribute ${name} must be a finite number`)
  }
  output.push(` ${name}="${String(value)}"`)
}

function customAttributes(
  output: string[],
  usedNames: Set<string>,
  value: unknown
): void {
  if (value === undefined) return
  if (!Array.isArray(value)) {
    throw new TypeError("HTML custom attributes must be an Array")
  }
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i]
    if (!isAttribute(item)) {
      throw new TypeError(
        "HTML custom attributes must be created with html.attribute"
      )
    }
    const normalized = item.name.toLowerCase()
    if (usedNames.has(normalized)) {
      throw new TypeError(`duplicate HTML custom attribute ${item.name}`)
    }
    usedNames.add(normalized)
    output.push(` ${item.name}="${escapeAttribute(item.value)}"`)
  }
}

function escapeText(value: string): string {
  const len = value.length
  let last = 0
  let escaped = ""
  for (let i = 0; i < len; i += 1) {
    const code = value.charCodeAt(i)
    let replacement: string
    if (code === 38) replacement = "&amp;"
    else if (code === 60) replacement = "&lt;"
    else if (code === 62) replacement = "&gt;"
    // A parser turns a bare CR into LF.
    else if (code === 13) replacement = "&#13;"
    else continue
    if (last < i) escaped += value.slice(last, i)
    escaped += replacement
    last = i + 1
  }
  if (last === 0) return value
  return last < len ? escaped + value.slice(last) : escaped
}

function escapeAttribute(value: string): string {
  const len = value.length
  let last = 0
  let escaped = ""
  for (let i = 0; i < len; i += 1) {
    const code = value.charCodeAt(i)
    let replacement: string
    if (code === 38) replacement = "&amp;"
    else if (code === 60) replacement = "&lt;"
    else if (code === 62) replacement = "&gt;"
    // A parser turns a bare CR into LF.
    else if (code === 13) replacement = "&#13;"
    else if (code === 34) replacement = "&quot;"
    else if (code === 39) replacement = "&#39;"
    else continue
    if (last < i) escaped += value.slice(last, i)
    escaped += replacement
    last = i + 1
  }
  if (last === 0) return value
  return last < len ? escaped + value.slice(last) : escaped
}

function expectEventMapper<Event, Action>(
  name: string,
  value: unknown
): (event: Event) => Action {
  if (typeof value !== "function") {
    throw new TypeError(`HTML event ${name} must be a function`)
  }
  return value as (event: Event) => Action
}

function optionalEventControl(name: string, value: unknown): boolean {
  if (value === undefined) return false
  if (typeof value !== "boolean") {
    throw new TypeError(`HTML event control ${name} must be a boolean`)
  }
  return value
}

function eventTargetNumber(name: string, target: unknown): number {
  const value = eventTargetProperty(name, target)
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new TypeError(`DOM event source ${name} must be a finite number`)
  }
  return value
}

function eventTargetInt(name: string, target: unknown): number {
  const value = eventTargetNumber(name, target)
  if (!Number.isSafeInteger(value)) {
    throw new TypeError(`DOM event source ${name} must be a safe integer`)
  }
  return value === 0 ? 0 : value
}

function eventTargetString(name: string, target: unknown): string {
  const value = eventTargetProperty(name, target)
  if (typeof value !== "string") {
    throw new TypeError(`DOM event target ${name} must be a string`)
  }
  return value
}

function eventTargetBoolean(name: string, target: unknown): boolean {
  const value = eventTargetProperty(name, target)
  if (typeof value !== "boolean") {
    throw new TypeError(`DOM event target ${name} must be a boolean`)
  }
  return value
}

function eventTargetProperty(name: string, target: unknown): unknown {
  if ((typeof target !== "object" && typeof target !== "function") || !target) {
    throw new TypeError("DOM event source must expose snapshot state")
  }
  return Reflect.get(target, name)
}

function expectProps(value: unknown): Readonly<Record<string, unknown>> {
  return expectRecord(value, "HTML tag props")
}

function expectRecord(
  value: unknown,
  label: string
): Readonly<Record<string, unknown>> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new TypeError(`${label} must be a record`)
  }
  return value as Readonly<Record<string, unknown>>
}

function expectStyleValue(name: string, value: unknown): string {
  if (typeof value !== "string") {
    throw new TypeError(`HTML style ${name} must be a string`)
  }
  return value
}

export function camelToKebab(value: string): string {
  return value.replaceAll(
    /[A-Z]/g,
    (character) => `-${character.toLowerCase()}`
  )
}

function isStyle(value: unknown): value is Style {
  return typeof value === "object" && value !== null && STYLE in value
}

function expectTag(value: unknown): Tag {
  if (typeof value !== "object" || value === null || !(TAG in value)) {
    throw new TypeError("custom HTML tags must be created with html.customTag")
  }
  return value as Tag
}

function isAttribute(value: unknown): value is Attribute {
  return typeof value === "object" && value !== null && ATTRIBUTE in value
}

function isWebUrl(value: unknown): value is WebUrl {
  return typeof value === "object" && value !== null && WEB_URL in value
}

function isElementRef(value: unknown): value is ElementRef {
  return typeof value === "object" && value !== null && ELEMENT_REF in value
}

function isHtml<Action>(value: unknown): value is Html<Action> {
  return typeof value === "object" && value !== null && HTML_NODE in value
}

type ListValue =
  | Readonly<{ tag: "Empty" }>
  | Readonly<{ tag: "Cons"; head: unknown; tail: ListValue }>

function isList(value: unknown): value is ListValue {
  return (
    typeof value === "object" &&
    value !== null &&
    (Reflect.get(value, "tag") === "Empty" ||
      Reflect.get(value, "tag") === "Cons")
  )
}
