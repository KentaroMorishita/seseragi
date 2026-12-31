import { createBrowserDom } from "../../src/browser/dom"
import {
  ariaExpandedTarget,
  awaitMount,
  awaitObservation,
  bind,
  bindAttribute,
  bindChecked,
  bindRegion,
  bindStyle,
  bindText,
  bindValue,
  ClearRenderedDom,
  createDomTarget,
  type Dom,
  type DomContent,
  type DomMount,
  type DomObservation,
  defaultOptions,
  disabledTarget,
  disconnect,
  HydrateOrReplace,
  HydrateStrict,
  mount,
  mountContent,
  observeResize,
  PreserveRenderedDom,
  content as reactiveContent,
  stringAttributeTarget,
  textTarget,
  unmount,
} from "../../src/dom"
import {
  acquireRelease,
  createEffectExecution,
  type Effect,
  fail,
  run,
  scoped,
  unit,
} from "../../src/effect"
import {
  button,
  type ChangeEvent,
  capturePointer,
  Dispatch,
  div,
  elementRef,
  fragment,
  IgnoreEvent,
  input,
  option,
  type PointerEvent,
  p,
  select,
  span,
  style,
  textarea,
} from "../../src/html"
import { serviceSuccess } from "../../src/service"
import {
  combine,
  constant,
  distinct,
  type MutableSignal,
  make,
  map,
  planSet,
  transaction,
  update,
} from "../../src/signal"
import { Just, type Maybe, Nothing } from "../../src/sum"
import { g, rect, svg, toHtml, viewBoxTarget, xTarget } from "../../src/svg"

declare global {
  interface Window {
    /** Set once the page can be dragged; see the end of this file. */
    domLifecycleDrag?: Readonly<{
      readonly swap: () => Promise<unknown>
      readonly log: readonly string[]
    }>
    /** What the pointer handlers read; see the end of this file. */
    domLifecyclePointers?: readonly string[]
    domLifecycleResult?: Readonly<{
      readonly changeSnapshots: readonly ChangeEvent[]
      readonly strictMismatchPath: readonly number[]
      readonly dispatched: number
      readonly duplicateTargetRejected: boolean
      readonly coarseUpdateRendered: boolean
      readonly hydrationPreservedIdentity: boolean
      readonly replacementPreservedAncestor: boolean
      readonly reactiveLeafIsolation: boolean
      readonly reactiveRegionIsolation: boolean
      readonly reactiveRegionCleanup: boolean
      readonly reactiveTransactionStable: boolean
      readonly reactiveDistinctSkippedWrite: boolean
      readonly reactiveHydrationPreservedIdentity: boolean
      readonly reactiveUnmountStoppedUpdates: boolean
      readonly keyedRegionHydrationPreservedIdentity: boolean
      readonly keyedRegionPreservedIdentity: boolean
      readonly keyedRegionFocusSelection: boolean
      readonly keyedRegionBoundedMutations: boolean
      readonly keyedRegionCleanup: boolean
      readonly keyedRegionDiagnostics: boolean
      readonly keyedSvgNamespacePreserved: boolean
      readonly typedBindingPreservedHydrationIdentity: boolean
      readonly typedBindingValuesUpdated: boolean
      readonly typedBindingMissingRefRejected: boolean
      readonly typedBindingKindMismatchRejected: boolean
      readonly cancellationReleasedTarget: boolean
      readonly targetRemoval: string
      readonly scopeEndReleasedTarget: readonly boolean[]
      readonly unmountDuringDispatch: Readonly<
        Record<string, readonly string[]>
      >
      readonly keyedFocus: Readonly<Record<string, string>>
      readonly keyedControls: Readonly<Record<string, readonly unknown[]>>
      readonly observationEnds: readonly string[]
    }>
  }
}

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message)
}

async function effectValue<Value>(
  effect: Effect<Record<string, never>, unknown, Value>
) {
  const result = await run(effect, {})
  assert(result.kind === "success", "expected effect success")
  return result.value as Value
}

async function unmountTwice<Failure>(mounted: DomMount<Failure>) {
  for (let index = 0; index < 2; index += 1) {
    const result = await run(unmount(mounted), {})
    assert(result.kind === "success", "unmount must be idempotent")
  }
}

// A mount lives as long as the run that made it, so these share one that
// lasts as long as the page.
const page = createEffectExecution()

const host = document.createElement("main")
document.body.append(host)

const mismatchRoot = document.createElement("div")
mismatchRoot.innerHTML = "<p>server</p>"
host.append(mismatchRoot)
const mismatchDom = createBrowserDom(document, () => undefined)
const mismatch = await mismatchDom.service.mount(
  {
    ...defaultOptions(unit),
    hydration: HydrateStrict,
    cleanup: PreserveRenderedDom,
  },
  createDomTarget(mismatchRoot),
  async () => serviceSuccess(unit),
  constant(p({ children: "client" }))
)
assert(mismatch.kind === "failure", "strict mismatch must reject mount")
assert(mismatch.error.tag === "HydrationMismatch", "expected mismatch error")
assert(
  mismatchRoot.innerHTML === "<p>server</p>",
  "strict mismatch must not mutate server DOM"
)

const hydrationRoot = document.createElement("div")
hydrationRoot.innerHTML = '<button type="button">go</button>'
host.append(hydrationRoot)
const hydratedButton = hydrationRoot.firstElementChild
let dispatched = 0
const hydrationDom = createBrowserDom(document, () => undefined)
const hydration = await hydrationDom.service.mount(
  {
    ...defaultOptions(unit),
    hydration: HydrateStrict,
    cleanup: PreserveRenderedDom,
  },
  createDomTarget(hydrationRoot),
  async () => {
    dispatched += 1
    return serviceSuccess(unit)
  },
  constant(button({ onClick: "go", children: "go" }))
)
assert(hydration.kind === "success", "matching hydration must mount")
const hydrationPreservedIdentity =
  hydrationRoot.firstElementChild === hydratedButton
const duplicate = await hydrationDom.service.mount(
  defaultOptions(unit),
  createDomTarget(hydrationRoot),
  async () => serviceSuccess(unit),
  constant(p({ children: "duplicate" }))
)
const duplicateTargetRejected =
  duplicate.kind === "failure" &&
  duplicate.error.tag === "DomTargetAlreadyMounted"
hydrationRoot.querySelector("button")?.click()
await Promise.resolve()
await unmountTwice(hydration.value)
hydrationRoot.querySelector("button")?.click()
await Promise.resolve()
assert(dispatched === 1, "preserved DOM listener must be removed on unmount")

const replacementRoot = document.createElement("div")
replacementRoot.innerHTML = "<div><p>stable</p><span>server</span></div>"
host.append(replacementRoot)
const replacementSection = replacementRoot.firstElementChild
const stableParagraph = replacementSection?.firstElementChild
const replacementDom = createBrowserDom(document, () => undefined)
const replacement = await replacementDom.service.mount(
  {
    ...defaultOptions(unit),
    hydration: HydrateOrReplace,
    cleanup: ClearRenderedDom,
  },
  createDomTarget(replacementRoot),
  async () => serviceSuccess(unit),
  constant(
    div({
      children: [p({ children: "stable" }), span({ children: "client" })],
    })
  )
)
assert(replacement.kind === "success", "replace hydration must mount")
const replacementPreservedAncestor =
  replacementRoot.firstElementChild === replacementSection &&
  replacementRoot.querySelector("p") === stableParagraph &&
  replacementRoot.querySelector("span")?.textContent === "client"
await unmountTwice(replacement.value)

const updateRoot = document.createElement("div")
host.append(updateRoot)
const updateDom = createBrowserDom(document, () => undefined)
const count = await effectValue<MutableSignal<number>>(make(0))
const content = map(
  (value: number) => span({ id: "count", children: String(value) }),
  count
)
const updating = await updateDom.service.mount(
  defaultOptions(unit),
  createDomTarget(updateRoot),
  async () => serviceSuccess(unit),
  content
)
assert(updating.kind === "success", "fresh mount must succeed")
await effectValue(update((value: number) => value + 1, count))
await Promise.resolve()
const coarseUpdateRendered =
  updateRoot.querySelector("#count")?.textContent === "1"
assert(updateRoot.textContent === "1", "signal update must render text")
await unmountTwice(updating.value)
assert(
  updateRoot.childNodes.length === 0,
  "clear cleanup must remove managed DOM"
)
await effectValue(update((value: number) => value + 1, count))
await Promise.resolve()
assert(
  updateRoot.childNodes.length === 0,
  "unmount must unsubscribe from Signal"
)

const reactiveRoot = document.createElement("div")
host.append(reactiveRoot)
const reactiveDom = createBrowserDom(document, () => undefined)
const textSource = await effectValue<MutableSignal<string>>(make("zero"))
const attributeSource = await effectValue<MutableSignal<Maybe<string>>>(
  make(Just("zero"))
)
const valueSource = await effectValue<MutableSignal<string>>(make("start"))
const checkedSource = await effectValue<MutableSignal<boolean>>(make(false))
const styleSource = await effectValue<MutableSignal<Maybe<string>>>(
  make(Just("red"))
)
const leftSource = await effectValue<MutableSignal<number>>(make(0))
const rightSource = await effectValue<MutableSignal<number>>(make(0))
const transactionSource = combine(
  (left: number) => (right: number) => `${left}:${right}`,
  leftSource,
  rightSource
)
const rawDistinctSource = await effectValue<MutableSignal<string>>(make("same"))
const distinctSource = distinct(
  (left: string) => (right: string) => left === right,
  rawDistinctSource
)
const oldInnerSource = await effectValue<MutableSignal<string>>(make("old"))
const oldRegion = reactiveContent<string>(
  fragment([
    span({ id: "inner", children: "old" }),
    button({ id: "old-action", onClick: "old", children: "old action" }),
  ]),
  [bindText<string>("#inner", oldInnerSource)]
)
const regionSource = await effectValue<MutableSignal<DomContent<string>>>(
  make(oldRegion)
)
const initialReactive = div<string>({
  children: [
    span({ id: "static", children: "static" }),
    span({ id: "bound-text", title: "zero", children: "zero" }),
    input({
      id: "bound-input",
      value: "start",
      checked: false,
      onInput: () => "input",
    }),
    span({
      id: "bound-style",
      style: style({ color: "red" }),
      children: "styled",
    }),
    span({ id: "transaction", children: "0:0" }),
    span({ id: "distinct", children: "same" }),
    div({
      id: "region",
      children: [
        span({ id: "inner", children: "old" }),
        button({ id: "old-action", onClick: "old", children: "old action" }),
      ],
    }),
  ],
})
const reactive = reactiveContent<string>(initialReactive, [
  bindText<string>("#bound-text", textSource),
  bindAttribute<string>("#bound-text", "title", attributeSource),
  bindValue<string>("#bound-input", valueSource),
  bindChecked<string>("#bound-input", checkedSource),
  bindStyle<string>("#bound-style", "color", styleSource),
  bindText<string>("#transaction", transactionSource),
  bindText<string>("#distinct", distinctSource),
  bindRegion<string>("#region", regionSource),
])
let reactiveDispatches = 0
const reactiveMounted = await run(
  mountContent(
    {
      ...defaultOptions(unit),
      cleanup: PreserveRenderedDom,
    },
    createDomTarget(reactiveRoot),
    () => async () => {
      reactiveDispatches += 1
      return unit
    },
    reactive
  ),
  { dom: reactiveDom.service },
  page.context
)
assert(reactiveMounted.kind === "success", "reactive content must mount")
const staticSibling = reactiveRoot.querySelector("#static")
const boundText = reactiveRoot.querySelector("#bound-text")
const boundInput = reactiveRoot.querySelector<HTMLInputElement>("#bound-input")
const boundStyle = reactiveRoot.querySelector<HTMLElement>("#bound-style")
const regionElement = reactiveRoot.querySelector("#region")
const oldInner = reactiveRoot.querySelector("#inner")
const oldAction = reactiveRoot.querySelector<HTMLButtonElement>("#old-action")
assert(
  staticSibling !== null &&
    boundText !== null &&
    boundInput !== null &&
    boundStyle !== null &&
    regionElement !== null &&
    oldInner !== null &&
    oldAction !== null,
  "reactive DOM fixture must render every target"
)
const distinctWrites: MutationRecord[] = []
const distinctObserver = new MutationObserver((records) =>
  distinctWrites.push(...records)
)
distinctObserver.observe(reactiveRoot.querySelector("#distinct")!, {
  childList: true,
  characterData: true,
  subtree: true,
})
const transactionValues: string[] = []
const transactionObserver = new MutationObserver(() => {
  transactionValues.push(
    reactiveRoot.querySelector("#transaction")?.textContent ?? "missing"
  )
})
transactionObserver.observe(reactiveRoot.querySelector("#transaction")!, {
  childList: true,
  characterData: true,
  subtree: true,
})
await effectValue(update(() => "one", textSource))
await effectValue(update(() => Just("one"), attributeSource))
await effectValue(update(() => "next", valueSource))
await effectValue(update(() => true, checkedSource))
await effectValue(update(() => Just("blue"), styleSource))
await effectValue(
  transaction([planSet(1, leftSource), planSet(1, rightSource)])
)
await effectValue(update(() => "same", rawDistinctSource))
await new Promise((resolve) => setTimeout(resolve, 0))
const reactiveLeafIsolation =
  reactiveRoot.querySelector("#static") === staticSibling &&
  reactiveRoot.querySelector("#bound-text") === boundText &&
  boundText.textContent === "one" &&
  boundText.getAttribute("title") === "one" &&
  boundInput.value === "next" &&
  boundInput.checked &&
  boundStyle.style.getPropertyValue("color") === "blue"
const reactiveTransactionStable =
  reactiveRoot.querySelector("#transaction")?.textContent === "1:1" &&
  transactionValues.every((value) => value === "1:1")
const reactiveDistinctSkippedWrite = distinctWrites.length === 0

const newInnerSource = await effectValue<MutableSignal<string>>(make("new"))
const newRegion = reactiveContent<string>(
  fragment([
    span({ id: "new-inner", children: "new" }),
    button({ id: "new-action", onClick: "new", children: "new action" }),
  ]),
  [bindText<string>("#new-inner", newInnerSource)]
)
await effectValue(update(() => newRegion, regionSource))
const reactiveRegionIsolation =
  reactiveRoot.querySelector("#static") === staticSibling &&
  reactiveRoot.querySelector("#region") === regionElement &&
  reactiveRoot.querySelector("#new-inner")?.textContent === "new"
await effectValue(update(() => "stale", oldInnerSource))
regionElement.append(oldAction)
oldAction.click()
reactiveRoot.querySelector<HTMLButtonElement>("#new-action")?.click()
await Promise.resolve()
const reactiveRegionCleanup =
  oldInner.textContent === "old" && reactiveDispatches === 1
await unmountTwice(reactiveMounted.value)
await effectValue(update(() => "after-unmount", textSource))
const reactiveUnmountStoppedUpdates = boundText.textContent === "one"
distinctObserver.disconnect()
transactionObserver.disconnect()

const keyedRoot = document.createElement("div")
keyedRoot.innerHTML =
  '<div><div id="keyed-region"><input id="key-a" value="abcdef" type="text"><button id="key-b" type="button">Beta</button><p id="key-c">Gamma</p></div></div>'
host.append(keyedRoot)
const hydratedKeyA = keyedRoot.querySelector<HTMLInputElement>("#key-a")
const hydratedKeyB = keyedRoot.querySelector<HTMLButtonElement>("#key-b")
const hydratedKeyC = keyedRoot.querySelector<HTMLElement>("#key-c")
const keyedTextSource = await effectValue<MutableSignal<string>>(make("Beta"))
const initialKeyedRegion = reactiveContent<string>(
  fragment([
    input({ key: "a", id: "key-a", value: "abcdef" }),
    button({
      key: "b",
      id: "key-b",
      onClick: "before",
      children: "Beta",
    }),
    p({ key: "c", id: "key-c", children: "Gamma" }),
  ]),
  [bindText<string>("#key-b", keyedTextSource)]
)
const keyedRegionSource = await effectValue<MutableSignal<DomContent<string>>>(
  make(initialKeyedRegion)
)
const keyedDispatches: string[] = []
const keyedInitial = div<string>({
  children: div({
    id: "keyed-region",
    children: [
      input({ key: "a", id: "key-a", value: "abcdef" }),
      button({
        key: "b",
        id: "key-b",
        onClick: "before",
        children: "Beta",
      }),
      p({ key: "c", id: "key-c", children: "Gamma" }),
    ],
  }),
})
const keyedMounted = await run(
  mountContent(
    {
      ...defaultOptions(unit),
      hydration: HydrateStrict,
      cleanup: PreserveRenderedDom,
    },
    createDomTarget(keyedRoot),
    (action: string) => async () => {
      keyedDispatches.push(action)
      return unit
    },
    reactiveContent(keyedInitial, [
      bindRegion<string>("#keyed-region", keyedRegionSource),
    ])
  ),
  { dom: createBrowserDom(document, () => undefined).service },
  page.context
)
assert(
  keyedMounted.kind === "success",
  `keyed region must hydrate: ${JSON.stringify(keyedMounted)}`
)
const keyedRegionHydrationPreservedIdentity =
  keyedRoot.querySelector("#key-a") === hydratedKeyA &&
  keyedRoot.querySelector("#key-b") === hydratedKeyB &&
  keyedRoot.querySelector("#key-c") === hydratedKeyC
hydratedKeyA?.focus()
hydratedKeyA?.setSelectionRange(2, 4)
const keyedRegion = keyedRoot.querySelector("#keyed-region")!
const keyedMutations: MutationRecord[] = []
const keyedObserver = new MutationObserver((records) =>
  keyedMutations.push(...records)
)
keyedObserver.observe(keyedRegion, { childList: true })

const movedKeyedRegion = reactiveContent<string>(
  fragment([
    p({ key: "c", id: "key-c", children: "Gamma updated" }),
    button({
      key: "b",
      id: "key-b",
      onClick: "after",
      children: "Beta",
    }),
    span({ key: "d", id: "key-d", children: "Delta" }),
    input({ key: "a", id: "key-a", value: "abcdef" }),
  ]),
  [bindText<string>("#key-b", keyedTextSource)]
)
await effectValue(update(() => movedKeyedRegion, keyedRegionSource))
await new Promise((resolve) => setTimeout(resolve, 0))
const keyedRegionPreservedIdentity =
  keyedRoot.querySelector("#key-a") === hydratedKeyA &&
  keyedRoot.querySelector("#key-b") === hydratedKeyB &&
  keyedRoot.querySelector("#key-c") === hydratedKeyC &&
  [...keyedRegion.children].map((child) => child.id).join(",") ===
    "key-c,key-b,key-d,key-a" &&
  hydratedKeyC?.textContent === "Gamma updated"
const keyedRegionFocusSelection =
  document.activeElement === hydratedKeyA &&
  hydratedKeyA?.selectionStart === 2 &&
  hydratedKeyA.selectionEnd === 4
hydratedKeyB?.click()
await Promise.resolve()
assert(
  keyedDispatches.join(",") === "after",
  "retained keyed node must use the current event handler"
)
await effectValue(update(() => "Beta updated", keyedTextSource))
assert(hydratedKeyB?.textContent === "Beta updated", "binding must reattach")

const reducedKeyedRegion = reactiveContent<string>(
  fragment([
    input({ key: "a", id: "key-a", value: "abcdef" }),
    p({ key: "c", id: "key-c", children: "Gamma updated" }),
  ]),
  []
)
await effectValue(update(() => reducedKeyedRegion, keyedRegionSource))
await new Promise((resolve) => setTimeout(resolve, 0))
const detachedKeyBText = hydratedKeyB?.textContent
await effectValue(update(() => "stale", keyedTextSource))
const keyedRegionCleanup =
  !keyedRegion.contains(hydratedKeyB) &&
  hydratedKeyB?.textContent === detachedKeyBText
const keyedRegionBoundedMutations = !keyedMutations.some(
  (record) =>
    [...record.removedNodes].includes(hydratedKeyA!) &&
    [...record.removedNodes].includes(hydratedKeyB!) &&
    [...record.removedNodes].includes(hydratedKeyC!)
)
keyedObserver.disconnect()
await unmountTwice(keyedMounted.value)

async function rejectedKeyedRegion(
  children: readonly ReturnType<typeof span>[]
): Promise<string> {
  const root = document.createElement("div")
  host.append(root)
  const region = reactiveContent<string>(fragment(children), [])
  const mounted = await run(
    mountContent(
      defaultOptions(unit),
      createDomTarget(root),
      () => async () => unit,
      reactiveContent(
        div<string>({
          children: div({ id: "invalid-keyed-region", children }),
        }),
        [bindRegion<string>("#invalid-keyed-region", constant(region))]
      )
    ),
    { dom: createBrowserDom(document, () => undefined).service },
    page.context
  )
  assert(mounted.kind === "failure", "invalid keyed region must fail")
  assert(
    mounted.error.tag === "DomOperationFailed",
    "invalid keyed region must report a DOM operation failure"
  )
  return mounted.error.value
}

const mixedKeyFailure = await rejectedKeyedRegion([
  span({ key: "one", children: "one" }),
  span({ children: "missing" }),
])
const duplicateKeyFailure = await rejectedKeyedRegion([
  span({ key: "same", children: "one" }),
  span({ key: "same", children: "two" }),
])
const emptyKeyFailure = await rejectedKeyedRegion([
  span({ key: "", children: "empty" }),
])
const keyedRegionDiagnostics =
  mixedKeyFailure.includes("cannot mix keyed and unkeyed") &&
  duplicateKeyFailure.includes('duplicate key "same"') &&
  emptyKeyFailure.includes("keys must be non-empty Strings")

const keyedSvgRoot = document.createElement("div")
host.append(keyedSvgRoot)
const keyedSvgChild = rect<string>({
  key: "node",
  id: "keyed-svg-node",
  x: 1,
  y: 2,
  width: 3,
  height: 4,
})
const keyedSvgRegion = reactiveContent<string>(
  fragment([toHtml(keyedSvgChild)]),
  []
)
const keyedSvgMounted = await run(
  mountContent(
    defaultOptions(unit),
    createDomTarget(keyedSvgRoot),
    () => async () => unit,
    reactiveContent(
      toHtml(
        svg({
          children: g({ id: "keyed-svg-region", children: [keyedSvgChild] }),
        })
      ),
      [bindRegion<string>("#keyed-svg-region", constant(keyedSvgRegion))]
    )
  ),
  { dom: createBrowserDom(document, () => undefined).service },
  page.context
)
assert(keyedSvgMounted.kind === "success", "keyed SVG region must mount")
const keyedSvgNode = keyedSvgRoot.querySelector("#keyed-svg-node")
const keyedSvgNamespacePreserved =
  keyedSvgNode?.namespaceURI === "http://www.w3.org/2000/svg" &&
  keyedSvgNode.parentElement?.namespaceURI === "http://www.w3.org/2000/svg"
await unmountTwice(keyedSvgMounted.value)

const typedRoot = document.createElement("div")
typedRoot.innerHTML =
  '<div><span>zero</span><button aria-expanded="false" type="button">toggle</button><svg viewBox="0 0 10 10"><rect x="0" y="0" width="5" height="5"></rect></svg></div>'
host.append(typedRoot)
const typedTextElement = typedRoot.querySelector("span")
const typedButtonElement = typedRoot.querySelector("button")
const typedSvgElement = typedRoot.querySelector("svg")
const typedRectElement = typedRoot.querySelector("rect")
const typedTextRef = elementRef("typed-text")
const typedButtonRef = elementRef("typed-button")
const typedSvgRef = elementRef("typed-svg")
const typedRectRef = elementRef("typed-rect")
const typedTextSource = await effectValue<MutableSignal<string>>(make("zero"))
const typedDisabledSource = await effectValue<MutableSignal<boolean>>(
  make(false)
)
const typedExpandedSource = await effectValue<MutableSignal<boolean>>(
  make(false)
)
const typedViewBoxSource = await effectValue<MutableSignal<string>>(
  make("0 0 10 10")
)
const typedXSource = await effectValue<MutableSignal<number>>(make(0))
const typedInitial = div<string>({
  children: [
    span({ elementRef: typedTextRef, children: "zero" }),
    button({
      elementRef: typedButtonRef,
      ariaExpanded: false,
      children: "toggle",
    }),
    toHtml(
      svg({
        elementRef: typedSvgRef,
        viewBox: "0 0 10 10",
        children: [
          rect({
            elementRef: typedRectRef,
            x: 0,
            y: 0,
            width: 5,
            height: 5,
          }),
        ],
      })
    ),
  ],
})
const typedContent = reactiveContent<string>(typedInitial, [
  bind(textTarget(typedTextRef), typedTextSource),
  bind(disabledTarget(typedButtonRef), typedDisabledSource),
  bind(ariaExpandedTarget(typedButtonRef), typedExpandedSource),
  bind(viewBoxTarget(typedSvgRef), typedViewBoxSource),
  bind(xTarget(typedRectRef), typedXSource),
])
const typedDom = createBrowserDom(document, () => undefined)
const typedMounted = await run(
  mountContent(
    {
      ...defaultOptions(unit),
      hydration: HydrateStrict,
      cleanup: PreserveRenderedDom,
    },
    createDomTarget(typedRoot),
    () => async () => unit,
    typedContent
  ),
  { dom: typedDom.service },
  page.context
)
assert(
  typedMounted.kind === "success",
  `typed bindings must hydrate: ${JSON.stringify(typedMounted)}`
)
const typedBindingPreservedHydrationIdentity =
  typedRoot.querySelector("span") === typedTextElement &&
  typedRoot.querySelector("button") === typedButtonElement &&
  typedRoot.querySelector("svg") === typedSvgElement &&
  typedRoot.querySelector("rect") === typedRectElement
await effectValue(update(() => "one", typedTextSource))
await effectValue(update(() => true, typedDisabledSource))
await effectValue(update(() => true, typedExpandedSource))
await effectValue(update(() => "0 0 20 20", typedViewBoxSource))
await effectValue(update(() => 7.5, typedXSource))
const typedBindingValuesUpdated =
  typedTextElement?.textContent === "one" &&
  typedButtonElement?.hasAttribute("disabled") === true &&
  typedButtonElement?.getAttribute("aria-expanded") === "true" &&
  typedSvgElement?.getAttribute("viewBox") === "0 0 20 20" &&
  typedRectElement?.getAttribute("x") === "7.5"
await unmountTwice(typedMounted.value)

async function rejectedTypedBinding(
  referenceKind: "missing" | "mismatch"
): Promise<string> {
  const root = document.createElement("div")
  host.append(root)
  const reference = elementRef(`invalid-${referenceKind}`)
  const source = await effectValue<MutableSignal<string>>(make("value"))
  const initial =
    referenceKind === "missing"
      ? div<string>({ children: span({ children: "value" }) })
      : div<string>({
          children: span({ elementRef: reference, children: "value" }),
        })
  const binding =
    referenceKind === "missing"
      ? bind(textTarget(reference), source)
      : bind(viewBoxTarget(reference), source)
  const mounted = await run(
    mountContent(
      defaultOptions(unit),
      createDomTarget(root),
      () => async () => unit,
      reactiveContent(initial, [binding])
    ),
    { dom: createBrowserDom(document, () => undefined).service },
    page.context
  )
  assert(mounted.kind === "failure", "invalid typed binding must fail")
  assert(
    mounted.error.tag === "DomOperationFailed",
    "typed binding must report a DOM operation failure"
  )
  return mounted.error.value
}

const missingRefFailure = await rejectedTypedBinding("missing")
const kindMismatchFailure = await rejectedTypedBinding("mismatch")
const typedBindingMissingRefRejected =
  missingRefFailure.includes("matched 0 elements")
const typedBindingKindMismatchRejected = kindMismatchFailure.includes(
  "requires svg but found html"
)

// URL checks must run on initial values and later publications through both
// selector-based Maybe bindings and reference-based string bindings.
for (const typed of [false, true]) {
  for (const name of [
    "href",
    "src",
    "action",
    "formaction",
    "HREF",
    "xlink:href",
  ]) {
    for (const unsafe of [
      "javascript:void(0)",
      " JaVaScRiPt:void(0)",
      "java\tscript:void(0)",
      "data:text/html,unsafe",
      "//user:secret@example.com/path",
    ]) {
      for (const initialUnsafe of [false, true]) {
        const root = document.createElement("div")
        host.append(root)
        const reference = elementRef("url-target")
        const maybe = await effectValue<MutableSignal<Maybe<string>>>(
          make(Just(initialUnsafe ? unsafe : "/safe"))
        )
        const string = await effectValue<MutableSignal<string>>(
          make(initialUnsafe ? unsafe : "/safe")
        )
        const adapter = createBrowserDom(document, () => undefined)
        const mounted = await run(
          mountContent(
            { ...defaultOptions(unit), cleanup: PreserveRenderedDom },
            createDomTarget(root),
            () => async () => unit,
            reactiveContent(
              div<string>({ id: "url-target", elementRef: reference }),
              [
                typed
                  ? bind(stringAttributeTarget(reference, name), string)
                  : bindAttribute<string>("#url-target", name, maybe),
              ]
            )
          ),
          { dom: adapter.service },
          page.context
        )
        if (initialUnsafe) {
          assert(
            mounted.kind === "failure" &&
              mounted.error.tag === "DomOperationFailed",
            "unsafe initial URL must fail mount with a typed error"
          )
        } else {
          assert(mounted.kind === "success", "safe URL must mount")
          const target = root.querySelector("#url-target")!
          for (const value of [
            "",
            "#section",
            "?page=2",
            "../path",
            "//example.com/path",
            "https://example.com/path",
            "mailto:team@example.com",
            "tel:+813",
            "javascript&#58;void(0)",
            "javascript%3Avoid(0)",
          ]) {
            await effectValue(update(() => value, string))
            await effectValue(update(() => Just(value), maybe))
            assert(
              target.getAttribute(name) === value,
              "safe URL spelling must survive the DOM write"
            )
          }
          if (!typed) {
            await effectValue(update(() => Nothing, maybe))
            assert(
              !target.hasAttribute(name),
              "Nothing must remove URL attribute"
            )
            await effectValue(update(() => Just("/safe"), maybe))
          }
          const previous = target.getAttribute(name)
          await effectValue(update(() => unsafe, string))
          await effectValue(update(() => Just(unsafe), maybe))
          const finished = await run(awaitMount(mounted.value), {})
          assert(
            finished.kind === "failure" &&
              finished.error.tag === "DomFailure" &&
              finished.error.value.tag === "DomOperationFailed",
            "unsafe update must finish the mount with a typed error"
          )
          assert(
            target.getAttribute(name) === previous,
            "unsafe update must never reach setAttribute"
          )
          await effectValue(update(() => "/after-failure", string))
          await effectValue(update(() => Just("/after-failure"), maybe))
          assert(
            target.getAttribute(name) === previous,
            "failed mount must stop all subsequent binding updates"
          )
          await unmountTwice(mounted.value)
        }
        await adapter.dispose()
        root.remove()
      }
    }
  }
}

const reactiveHydrationRoot = document.createElement("div")
reactiveHydrationRoot.innerHTML =
  '<div><span id="hydrated-static">static</span><span id="hydrated-leaf">server</span></div>'
host.append(reactiveHydrationRoot)
const hydratedStatic = reactiveHydrationRoot.querySelector("#hydrated-static")
const hydratedLeaf = reactiveHydrationRoot.querySelector("#hydrated-leaf")
const hydratedSource = await effectValue<MutableSignal<string>>(make("server"))
const hydratedContent = reactiveContent<string>(
  div({
    children: [
      span({ id: "hydrated-static", children: "static" }),
      span({ id: "hydrated-leaf", children: "server" }),
    ],
  }),
  [bindText<string>("#hydrated-leaf", hydratedSource)]
)
const reactiveHydrationDom = createBrowserDom(document, () => undefined)
const hydratedMounted = await run(
  mountContent(
    {
      ...defaultOptions(unit),
      hydration: HydrateStrict,
      cleanup: PreserveRenderedDom,
    },
    createDomTarget(reactiveHydrationRoot),
    () => async () => unit,
    hydratedContent
  ),
  { dom: reactiveHydrationDom.service },
  page.context
)
assert(hydratedMounted.kind === "success", "reactive hydration must mount")
await effectValue(update(() => "client", hydratedSource))
const reactiveHydrationPreservedIdentity =
  reactiveHydrationRoot.querySelector("#hydrated-static") === hydratedStatic &&
  reactiveHydrationRoot.querySelector("#hydrated-leaf") === hydratedLeaf &&
  hydratedLeaf?.textContent === "client"
await unmountTwice(hydratedMounted.value)

const cancellationRoot = document.createElement("div")
host.append(cancellationRoot)
const cancellationDom = createBrowserDom(document, () => undefined)
const execution = createEffectExecution()
const mountedByEffect = await run(
  mount(
    defaultOptions(unit),
    createDomTarget(cancellationRoot),
    () => async () => unit,
    constant(p({ children: "cancel me" }))
  ),
  { dom: cancellationDom.service },
  execution.context
)
assert(mountedByEffect.kind === "success", "effect mount must succeed")
await execution.cancel()
assert(
  cancellationRoot.childNodes.length === 0,
  "root cancellation must cleanup"
)
const remounted = await cancellationDom.service.mount(
  defaultOptions(unit),
  createDomTarget(cancellationRoot),
  async () => serviceSuccess(unit),
  constant(p({ children: "again" }))
)
const cancellationReleasedTarget = remounted.kind === "success"
if (remounted.kind === "success") await unmountTwice(remounted.value)

const removedRoot = document.createElement("div")
host.append(removedRoot)
const removedDom = createBrowserDom(document, () => undefined)
const removed = await removedDom.service.mount(
  defaultOptions(unit),
  createDomTarget(removedRoot),
  async () => serviceSuccess(unit),
  constant(p({ children: "remove me" }))
)
assert(removed.kind === "success", "removal mount must succeed")
removedRoot.remove()
await new Promise((resolve) => setTimeout(resolve, 0))
const removalResult = await run(awaitMount(removed.value), {})
assert(removalResult.kind === "failure", "target removal must fail awaitMount")
const targetRemoval =
  removalResult.kind === "failure" && removalResult.error.tag === "DomFailure"
    ? removalResult.error.value.tag
    : "unexpected"

const changesRoot = document.createElement("div")
host.append(changesRoot)
const changesDom = createBrowserDom(document, () => undefined)
const changeSnapshots: ChangeEvent[] = []
const changes = await changesDom.service.mount(
  defaultOptions(unit),
  createDomTarget(changesRoot),
  async (snapshot: ChangeEvent) => {
    changeSnapshots.push(snapshot)
    return serviceSuccess(unit)
  },
  constant(
    div({
      children: [
        input({ inputType: "text", onChange: (event: ChangeEvent) => event }),
        input({ inputType: "number", onChange: (event: ChangeEvent) => event }),
        input({
          inputType: "checkbox",
          onChange: (event: ChangeEvent) => event,
        }),
        input({ inputType: "radio", onChange: (event: ChangeEvent) => event }),
        textarea({ onChange: (event: ChangeEvent) => event }),
        select({
          onChange: (event: ChangeEvent) => event,
          children: option({ value: "changed", children: "Changed" }),
        }),
      ],
    })
  )
)
assert(changes.kind === "success", "change controls must mount")
for (const element of changesRoot.querySelectorAll<
  HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement
>("input,textarea,select")) {
  element.value = element.type === "number" ? "42" : "changed"
  if (
    element instanceof HTMLInputElement &&
    (element.type === "checkbox" || element.type === "radio")
  )
    element.checked = true
  element.dispatchEvent(new Event("change", { bubbles: true }))
  await new Promise((resolve) => setTimeout(resolve, 0))
}
await unmountTwice(changes.value)

// A mount ends with the scope that made it, however that scope ends.
const lifetimeDom = createBrowserDom(document, () => undefined)
const lifetimeEnvironment = { dom: lifetimeDom.service }
const pause = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms))
const scopeEndReleasedTarget: boolean[] = []
for (const end of ["success", "failure", "cancellation"] as const) {
  const root = document.createElement("div")
  host.append(root)
  const execution = createEffectExecution()
  await run(
    scoped<typeof lifetimeEnvironment, unknown, undefined>(
      async (environment, context) => {
        await mount(
          defaultOptions(unit),
          createDomTarget(root),
          () => () => unit,
          constant(p({ children: "scoped" }))
        )(environment, context)
        assert(root.childNodes.length === 1, "the scoped mount must render")
        if (end === "failure") {
          return await fail("failed")(environment, context)
        }
        if (end === "cancellation") await execution.cancel()
        return unit
      }
    ),
    lifetimeEnvironment,
    execution.context
  ).catch(() => undefined)
  const again = await run(
    mount(
      defaultOptions(unit),
      createDomTarget(root),
      () => () => unit,
      constant(p({ children: "again" }))
    ),
    lifetimeEnvironment
  )
  scopeEndReleasedTarget.push(again.kind === "success")
  root.remove()
}

// Ending a mount cancels the running dispatch. The scope of the mount waits
// for its cleanup, and the dispatch can end the mount from anywhere.
const unmountDuringDispatch: Record<string, readonly string[]> = {}
for (const from of ["outside", "dispatch", "release", "acquire"] as const) {
  const root = document.createElement("div")
  host.append(root)
  const log: string[] = []
  const execution = createEffectExecution()
  const result = await run(
    mount<typeof lifetimeEnvironment, never, string>(
      defaultOptions(unit),
      createDomTarget(root),
      (action) =>
        scoped(async (environment, context) => {
          const end = async (place: typeof from) => {
            if (from === place) await unmount(mounted)({}, context)
          }
          await acquireRelease(
            async () => {
              log.push(`start ${action}`)
              await end("acquire")
              return unit
            },
            () => async () => {
              await end("release")
              await pause(30)
              log.push("released")
              return unit
            }
          )(environment, context)
          await end("dispatch")
          await new Promise<void>((resolve) => {
            const timer = setTimeout(() => {
              log.push("finished")
              resolve()
            }, 60)
            context?.onCancel(() => clearTimeout(timer))
          })
          return unit
        }),
      constant(button({ onClick: "go", children: "go" }))
    ),
    lifetimeEnvironment,
    execution.context
  )
  assert(result.kind === "success", "expected the mount to succeed")
  const mounted = result.value
  root.querySelector("button")?.click()
  root.querySelector("button")?.click()
  await pause(10)
  if (from === "outside") await run(unmount(mounted), {})
  const awaited = await Promise.race([
    run(awaitMount(mounted), {}).then((ended) => ended.kind),
    pause(2000).then(() => "stuck"),
  ])
  log.push(awaited)
  await Promise.race([
    execution.close().then(() => log.push("scope ended")),
    pause(2000),
  ])
  unmountDuringDispatch[from] = log
  root.remove()
}
// What a keyed region keeps stays as the user left it.
type ControlRow = Readonly<{ key: string; value: string; chosen: boolean }>
const controlRow = ({ key, value, chosen }: ControlRow) =>
  div<string>({
    key,
    children: [
      input({ id: `text-${key}`, value, onInput: () => "input" }),
      textarea({ id: `area-${key}`, value }),
      input({ id: `check-${key}`, inputType: "checkbox", checked: chosen }),
      select({
        id: `select-${key}`,
        children: [
          option({ value: "one", selected: !chosen, children: "one" }),
          option({ value: "two", selected: chosen, children: "two" }),
        ],
      }),
    ],
  })
const controlRoot = document.createElement("div")
host.append(controlRoot)
const controlRows = (rows: readonly ControlRow[]) =>
  reactiveContent<string>(fragment(rows.map(controlRow)), [])
const rowsOf = (keys: string) =>
  controlRows([...keys].map((key) => ({ key, value: key, chosen: false })))
const controlSource = await effectValue(make(rowsOf("abc")))
const showRows = (next: DomContent<string>) =>
  effectValue(update(() => next, controlSource))
const controlExecution = createEffectExecution()
const controlMounted = await run(
  mountContent(
    defaultOptions(unit),
    createDomTarget(controlRoot),
    () => async () => unit,
    reactiveContent(div<string>({ id: "control-rows", children: "" }), [
      bindRegion<string>("#control-rows", controlSource),
    ])
  ),
  { dom: createBrowserDom(document, () => undefined).service },
  controlExecution.context
)
assert(controlMounted.kind === "success", "the control rows must mount")
const controlOf = <Control extends Element>(id: string) =>
  controlRoot.querySelector<Control>(`#${id}`)!

const keyedFocus: Record<string, string> = {}
for (const [name, before, after] of [
  ["remove", "abc", "bc"],
  ["insert", "b", "abc"],
  ["swap", "ab", "ba"],
  ["reverse", "abcd", "dcba"],
  ["replace", "abc", "xby"],
  ["last", "abc", "cab"],
] as const) {
  await showRows(rowsOf(before))
  const field = controlOf<HTMLInputElement>("text-b")
  field.value = "typed"
  field.focus()
  field.setSelectionRange(1, 3)
  await showRows(rowsOf(after))
  const order = [...controlOf("control-rows").children]
    .map((row) => row.firstElementChild?.id.slice(-1))
    .join("")
  keyedFocus[name] = [
    order,
    field === controlOf("text-b") && document.activeElement === field,
    field.value,
    field.selectionStart,
    field.selectionEnd,
  ].join(" ")
}

const controlState = () => [
  controlOf<HTMLInputElement>("text-a").value,
  controlOf<HTMLTextAreaElement>("area-a").value,
  controlOf<HTMLInputElement>("check-a").checked,
  controlOf<HTMLSelectElement>("select-a").value,
]
const editControls = () => {
  controlOf<HTMLInputElement>("text-a").value = "typed"
  controlOf<HTMLTextAreaElement>("area-a").value = "typed"
  controlOf<HTMLInputElement>("check-a").checked = true
  controlOf<HTMLInputElement>("check-a").checked = false
  controlOf<HTMLSelectElement>("select-a").value = "one"
}
await showRows(rowsOf("a"))
editControls()
await showRows(rowsOf("ab"))
const unchangedControls = controlState()
await showRows(controlRows([{ key: "a", value: "next", chosen: true }]))
const changedControls = controlState()
await showRows(controlRows([{ key: "a", value: "", chosen: false }]))
const clearedControls = controlState()

// A composition keeps the text it is editing until it ends.
const composing = controlOf<HTMLInputElement>("text-a")
composing.dispatchEvent(
  new CompositionEvent("compositionstart", { bubbles: true })
)
composing.value = "composing"
await showRows(controlRows([{ key: "a", value: "later", chosen: false }]))
// The same value again must not drop the one that waits.
await showRows(controlRows([{ key: "a", value: "later", chosen: false }]))
const whileComposing = composing.value
composing.dispatchEvent(
  new CompositionEvent("compositionend", { bubbles: true })
)
await new Promise((resolve) => setTimeout(resolve, 20))
const keyedControls = {
  unchanged: unchangedControls,
  changed: changedControls,
  cleared: clearedControls,
  composition: [whileComposing, composing.value],
}
await controlExecution.cancel()

// An observation ends when its callback disconnects it or has a defect.
const observationEnds: string[] = []
for (const end of ["disconnect", "defect"] as const) {
  const observed = document.createElement("div")
  host.append(observed)
  let started = (_observation: DomObservation<never>): void => undefined
  const observing = new Promise<DomObservation<never>>((resolve) => {
    started = resolve
  })
  const execution = createEffectExecution()
  const result = await run(
    observeResize<{ dom: Dom }, never>(
      createDomTarget(observed),
      () => async () => {
        const observation = await observing
        if (end === "defect") throw new Error("defect")
        await effectValue(disconnect(observation))
        observationEnds.push("disconnected")
        return unit
      }
    ),
    { dom: createBrowserDom(document, () => undefined).service },
    execution.context
  )
  assert(result.kind === "success", "expected the observation to start")
  started(result.value)
  observationEnds.push(
    await Promise.race([
      run(awaitObservation(result.value), {}).then(
        (ended) => ended.kind,
        (error: Error) => error.message
      ),
      new Promise<string>((resolve) =>
        setTimeout(() => resolve("stuck"), 2000)
      ),
    ])
  )
  await execution.cancel()
  observed.remove()
}

window.domLifecycleResult = Object.freeze({
  changeSnapshots,
  strictMismatchPath: mismatch.error.value.path,
  dispatched,
  duplicateTargetRejected,
  coarseUpdateRendered,
  hydrationPreservedIdentity,
  replacementPreservedAncestor,
  reactiveLeafIsolation,
  reactiveRegionIsolation,
  reactiveRegionCleanup,
  reactiveTransactionStable,
  reactiveDistinctSkippedWrite,
  reactiveHydrationPreservedIdentity,
  reactiveUnmountStoppedUpdates,
  keyedRegionHydrationPreservedIdentity,
  keyedRegionPreservedIdentity,
  keyedRegionFocusSelection,
  keyedRegionBoundedMutations,
  keyedRegionCleanup,
  keyedRegionDiagnostics,
  keyedSvgNamespacePreserved,
  typedBindingPreservedHydrationIdentity,
  typedBindingValuesUpdated,
  typedBindingMissingRefRejected,
  typedBindingKindMismatchRejected,
  cancellationReleasedTarget,
  targetRemoval,
  scopeEndReleasedTarget,
  unmountDuringDispatch,
  keyedFocus,
  keyedControls,
  observationEnds,
})
// The test drags one of these with a real pointer while they swap places.
const dragRoot = document.createElement("div")
dragRoot.style.cssText = "position: fixed; left: 0; top: 0"
host.append(dragRoot)
const dragLog: string[] = []
const dragRows = (keys: string) =>
  reactiveContent<string>(
    fragment(
      [...keys].map((key) =>
        div<string>({
          key,
          id: `drag-${key}`,
          children: `drag ${key}`,
          onPointerDown: (event) => capturePointer(event, Dispatch("down")),
          onPointerMove: () => Dispatch("move"),
          onPointerUp: () => Dispatch("up"),
        })
      )
    ),
    []
  )
const dragSource = await effectValue(make(dragRows("ab")))
const dragMounted = await run(
  mountContent(
    defaultOptions(unit),
    createDomTarget(dragRoot),
    (action: string) => () => {
      if (dragLog.at(-1) !== action) dragLog.push(action)
      return unit
    },
    reactiveContent(div<string>({ id: "drag-rows", children: "" }), [
      bindRegion<string>("#drag-rows", dragSource),
    ])
  ),
  { dom: createBrowserDom(document, () => undefined).service },
  createEffectExecution().context
)
assert(dragMounted.kind === "success", "the rows to drag must mount")
window.domLifecycleDrag = {
  swap: () => effectValue(update(() => dragRows("ba"), dragSource)),
  log: dragLog,
}
// The test presses a real pointer here and releases it outside.
const pointerRoot = document.createElement("div")
pointerRoot.style.cssText = "position: fixed; left: 0; top: 100px"
host.append(pointerRoot)
const pointerLog: string[] = []
const pointerNote = (name: string) => (event: PointerEvent) => {
  const entry = `${name} ${event.activePointerCount}`
  if (pointerLog.at(-1) !== entry) pointerLog.push(entry)
  return IgnoreEvent
}
const pointerMounted = await createBrowserDom(
  document,
  () => undefined
).service.mount(
  defaultOptions(unit),
  createDomTarget(pointerRoot),
  async () => serviceSuccess(unit),
  constant(
    div({
      id: "press",
      children: "press",
      onPointerDown: pointerNote("down"),
      onPointerMove: pointerNote("move"),
      onPointerUp: pointerNote("up"),
    })
  )
)
assert(pointerMounted.kind === "success", "the pointer target must mount")
window.domLifecyclePointers = pointerLog

// The references of a content are collected once, however many bindings use
// them, and one that a region adds later is still its own.
const manyRoot = document.createElement("div")
host.append(manyRoot)
const manyRefs = Array.from({ length: 50 }, (_, index) =>
  elementRef(`many-${index}`)
)
const manyContent = (label: string) =>
  reactiveContent(
    div({
      children: manyRefs.map((reference) => span({ elementRef: reference })),
    }),
    manyRefs.map((reference, index) =>
      bind(textTarget(reference), constant(`${label}${index}`))
    )
  )
const manySource = await effectValue(make(manyContent("a")))
const collections: string[] = []
const queryAll = Element.prototype.querySelectorAll
Element.prototype.querySelectorAll = function (this: Element, query: string) {
  if (query === "[data-ssrg-ref]") collections.push(query)
  return queryAll.call(this, query)
} as typeof queryAll
try {
  const manyMounted = await run(
    mountContent(
      defaultOptions(unit),
      createDomTarget(manyRoot),
      () => () => unit,
      reactiveContent(div({ id: "many" }), [bindRegion("#many", manySource)])
    ),
    { dom: createBrowserDom(document, () => undefined).service },
    createEffectExecution().context
  )
  assert(manyMounted.kind === "success", "many references must mount")
  for (const label of ["a", "b"]) {
    if (label === "b") {
      await effectValue(update(() => manyContent("b"), manySource))
    }
    assert(
      [...manyRoot.querySelectorAll("span")].every(
        (element, index) => element.textContent === `${label}${index}`
      ),
      "each reference must bind its own element"
    )
  }
  assert(collections.length === 2, "each content collects references once")
  await unmountTwice(manyMounted.value)
} finally {
  Element.prototype.querySelectorAll = queryAll
}

document.documentElement.dataset.domLifecycle = "complete"
