import {
  createDomMount,
  createDomObservation,
  createDomTarget,
  type Dom,
  type DomBinding,
  type DomContent,
  type DomDispatch,
  type DomError,
  type DomMount,
  type DomObservation,
  type DomOptions,
  type DomRuntimeError,
  type DomTarget,
  domTargetValue,
  type ElementRect,
} from "../dom"
import { type Unit, unit } from "../effect"
import {
  camelToKebab,
  DOM_WRITTEN_ATTRIBUTE,
  type DomEventHandler,
  type DomEventResolution,
  type DomRender,
  elementRefId,
  type Html,
  messageFromDomEvent,
  renderForDom,
  resolveDomEvent,
  validateAttributeValue,
} from "../html"
import { isScalarText } from "../scalar-text"
import { type ServiceResult, serviceFailure, serviceSuccess } from "../service"
import {
  publicationIdForInstrumentation,
  type Signal,
  type Subscription,
  subscribe,
  unsubscribe,
} from "../signal"
import { createImeInputCoordinator } from "./ime-input"

export type BrowserDom = Readonly<{
  readonly service: Dom
  readonly dispose: () => Promise<void>
}>

export type BrowserDomMutationSummary = Readonly<{
  readonly text: number
  readonly attribute: number
  readonly property: number
  readonly style: number
  readonly inserted: number
  readonly moved: number
  readonly removed: number
  readonly replaced: number
}>

export type BrowserDomLogicalTarget = Readonly<{
  readonly kind: "selector" | "reference"
  readonly value: string
}>

export type BrowserDomResolvedTarget = Readonly<{
  readonly nodeId: string
  readonly namespace: "html" | "svg"
  readonly tag: string
}>

export type BrowserDomTraceEvent =
  | Readonly<{
      readonly schema: 1
      readonly sequence: number
      readonly mountId: string
      readonly scopeId: string
      readonly transactionId: number | null
      readonly activeSubscriptions: number
      readonly activeListeners: number
      readonly type: "scope"
      readonly operation: "attach" | "cleanup"
    }>
  | Readonly<{
      readonly schema: 1
      readonly sequence: number
      readonly mountId: string
      readonly scopeId: string
      readonly transactionId: number | null
      readonly activeSubscriptions: number
      readonly activeListeners: number
      readonly type: "binding-resolved"
      readonly bindingId: string
      readonly bindingKind: DomBinding<unknown>["kind"]
      readonly logicalTarget: BrowserDomLogicalTarget
      readonly resolvedTarget: BrowserDomResolvedTarget
    }>
  | Readonly<{
      readonly schema: 1
      readonly sequence: number
      readonly mountId: string
      readonly scopeId: string
      readonly transactionId: number | null
      readonly activeSubscriptions: number
      readonly activeListeners: number
      readonly type: "binding-update"
      readonly bindingId: string
      readonly bindingKind: DomBinding<unknown>["kind"]
      readonly logicalTarget: BrowserDomLogicalTarget
      readonly resolvedTarget: BrowserDomResolvedTarget
      readonly outcome: "write" | "equal-skip" | "deferred"
      readonly mutations: BrowserDomMutationSummary
    }>

export type BrowserDomTrace = (event: BrowserDomTraceEvent) => void

export type BrowserDomInstrumentation = Readonly<{
  readonly trace: BrowserDomTrace
}>

type BrowserDomTraceInput<Trace = BrowserDomTraceEvent> =
  Trace extends BrowserDomTraceEvent
    ? Omit<Trace, "schema" | "sequence">
    : never

type BrowserDomLeafMutation = "text" | "attribute" | "property" | "style"
type BrowserDomBindingApplication =
  | "none"
  | "deferred"
  | BrowserDomLeafMutation
  | BrowserDomMutationSummary

type MutableDomMutationSummary = {
  -readonly [Key in keyof BrowserDomMutationSummary]: number
}

const NO_DOM_MUTATIONS: BrowserDomMutationSummary =
  /* @__PURE__ */
  Object.freeze({
    text: 0,
    attribute: 0,
    property: 0,
    style: 0,
    inserted: 0,
    moved: 0,
    removed: 0,
    replaced: 0,
  })

function mutableDomMutations(): MutableDomMutationSummary {
  return { ...NO_DOM_MUTATIONS }
}

function freezeDomMutations(
  summary: MutableDomMutationSummary
): BrowserDomMutationSummary {
  return Object.freeze({ ...summary })
}

function bindingMutationSummary(
  application: Exclude<BrowserDomBindingApplication, "deferred">
): BrowserDomMutationSummary {
  if (typeof application !== "string") return application
  if (application === "none") return NO_DOM_MUTATIONS
  return Object.freeze({ ...NO_DOM_MUTATIONS, [application]: 1 })
}

function hasDomMutations(summary: BrowserDomMutationSummary): boolean {
  return Object.values(summary).some((count) => count > 0)
}

function logicalBindingTarget(
  binding: DomBinding<unknown>
): BrowserDomLogicalTarget {
  if (binding.reference !== undefined) {
    return Object.freeze({
      kind: "reference" as const,
      value: elementRefId(binding.reference),
    })
  }
  return Object.freeze({
    kind: "selector" as const,
    value: binding.selector,
  })
}

function resolvedBindingTarget(
  target: Element,
  identify: (target: Element) => string
): BrowserDomResolvedTarget {
  return Object.freeze({
    nodeId: identify(target),
    namespace:
      target.namespaceURI === "http://www.w3.org/2000/svg" ? "svg" : "html",
    tag: target.localName,
  })
}

export type DomEventBindings<Action> = Readonly<{
  readonly replace: (render: DomRender<Action>) => void
  readonly set: (scope: string, render: DomRender<Action>) => void
  readonly clear: (scope: string) => void
  readonly handler: (id: string) => DomEventHandler<Action> | undefined
}>

export const BROWSER_DOM_EVENT_BINDINGS = /* @__PURE__ */ Object.freeze([
  Object.freeze({ nativeKind: "click", handlerKind: "click", capture: false }),
  Object.freeze({
    nativeKind: "focusin",
    handlerKind: "focus",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "focusout",
    handlerKind: "blur",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "keydown",
    handlerKind: "keydown",
    capture: false,
  }),
  Object.freeze({ nativeKind: "keyup", handlerKind: "keyup", capture: false }),
  Object.freeze({
    nativeKind: "mousedown",
    handlerKind: "mousedown",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "mouseup",
    handlerKind: "mouseup",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "pointerdown",
    handlerKind: "pointerdown",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "pointermove",
    handlerKind: "pointermove",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "pointerup",
    handlerKind: "pointerup",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "pointercancel",
    handlerKind: "pointercancel",
    capture: false,
  }),
  Object.freeze({ nativeKind: "wheel", handlerKind: "wheel", capture: false }),
  Object.freeze({
    nativeKind: "dblclick",
    handlerKind: "dblclick",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "contextmenu",
    handlerKind: "contextmenu",
    capture: false,
  }),
  Object.freeze({ nativeKind: "scroll", handlerKind: "scroll", capture: true }),
  Object.freeze({ nativeKind: "input", handlerKind: "input", capture: false }),
  Object.freeze({
    nativeKind: "change",
    handlerKind: "change",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "change",
    handlerKind: "file-change",
    capture: false,
  }),
  Object.freeze({
    nativeKind: "submit",
    handlerKind: "submit",
    capture: false,
  }),
] as const)

/**
 * The handlers that an event reaches, from its target outwards. An event that
 * does not bubble, such as scroll, belongs to its target alone.
 */
function handlerPath<Action>(
  mount: Element,
  target: Element,
  kind: DomEventHandler<Action>["kind"],
  bubbles: boolean,
  bindings: DomEventBindings<Action>
): ReadonlyArray<{
  readonly matched: HTMLElement
  readonly handler: DomEventHandler<Action>
}> {
  const attribute = `data-ssrg-event-${kind}`
  const selector = `[${attribute}]`
  const path: { matched: HTMLElement; handler: DomEventHandler<Action> }[] = []
  if (!bubbles && !target.matches(selector)) return path
  let matched = target.closest<HTMLElement>(selector)
  while (matched !== null && mount.contains(matched)) {
    const handler = bindings.handler(matched.getAttribute(attribute) ?? "")
    if (handler?.kind === kind) path.push({ matched, handler })
    if (!bubbles) break
    matched = matched.parentElement?.closest<HTMLElement>(selector) ?? null
  }
  return path
}

export function applyDomEventResolution<Action>(
  event: Pick<Event, "preventDefault" | "stopPropagation">,
  resolution: DomEventResolution<Action>,
  enqueue: (action: Action) => void,
  applySynchronousControl: (
    resolution: DomEventResolution<Action>
  ) => void = () => {}
): void {
  if (resolution.preventDefault) event.preventDefault()
  if (resolution.stopPropagation) event.stopPropagation()
  applySynchronousControl(resolution)
  if (resolution.kind === "dispatch") enqueue(resolution.action)
}

type PointerLifecycle = Readonly<{
  readonly activeCount: () => number
  readonly begin: (event: Event) => void
  readonly end: (event: Event) => void
  readonly applyControl: (
    event: Event,
    target: Element,
    resolution: DomEventResolution<unknown>
  ) => void
  readonly finish: (event: Event) => void
  readonly endOutside: (event: Event) => void
  readonly loseCapture: (event: Event) => void
  readonly consumeCompatibilityClick: (event: Event) => boolean
  readonly capturedWithin: (root: Element) => boolean
  readonly releaseWithin: (root: Element) => void
  readonly prune: () => void
  readonly clear: () => void
}>

function createPointerLifecycle(
  document: Document,
  mount: Element
): PointerLifecycle {
  const active = new Set<number>()
  const captures = new Map<number, Element>()
  const clickIntents = new Set<number>()
  const pendingClicks = new Map<number, number>()

  const pointerIdOf = (event: Event): number | undefined => {
    const pointerId = (event as { readonly pointerId?: unknown }).pointerId
    return typeof pointerId === "number" && Number.isInteger(pointerId)
      ? pointerId
      : undefined
  }

  const release = (pointerId: number): void => {
    const target = captures.get(pointerId)
    captures.delete(pointerId)
    if (target === undefined) return
    try {
      if (target.isConnected) target.releasePointerCapture(pointerId)
    } catch {
      // Native capture can already be gone after removal or cancellation.
    }
  }

  const forget = (pointerId: number): void => {
    active.delete(pointerId)
    clickIntents.delete(pointerId)
    release(pointerId)
  }

  return Object.freeze({
    activeCount: () => active.size,
    begin(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return
      const pendingClick = pendingClicks.get(pointerId)
      if (pendingClick !== undefined) {
        document.defaultView!.clearTimeout(pendingClick)
        pendingClicks.delete(pointerId)
      }
      active.add(pointerId)
    },
    end(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId !== undefined) active.delete(pointerId)
    },
    applyControl(event, target, resolution) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return
      if (resolution.pointerControl === "capture") {
        const previous = captures.get(pointerId)
        if (previous !== undefined && previous !== target) release(pointerId)
        target.setPointerCapture(pointerId)
        captures.set(pointerId, target)
      } else if (resolution.pointerControl === "release") {
        release(pointerId)
      }
      if (resolution.suppressCompatibilityClick === true) {
        clickIntents.add(pointerId)
      }
    },
    finish(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return
      const suppressClick = clickIntents.delete(pointerId)
      if (event.type === "pointerup" && suppressClick) {
        const previous = pendingClicks.get(pointerId)
        if (previous !== undefined) {
          document.defaultView!.clearTimeout(previous)
        }
        const timer = document.defaultView!.setTimeout(() => {
          pendingClicks.delete(pointerId)
        }, 500)
        pendingClicks.set(pointerId, timer)
      }
      release(pointerId)
    },
    endOutside(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return
      if (event.target instanceof document.defaultView!.Node) {
        if (mount.contains(event.target)) return
      }
      forget(pointerId)
    },
    loseCapture(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return
      active.delete(pointerId)
      clickIntents.delete(pointerId)
      captures.delete(pointerId)
    },
    consumeCompatibilityClick(event) {
      const pointerId = pointerIdOf(event)
      if (pointerId === undefined) return false
      const timer = pendingClicks.get(pointerId)
      if (timer === undefined) return false
      document.defaultView!.clearTimeout(timer)
      pendingClicks.delete(pointerId)
      return true
    },
    capturedWithin: (root) =>
      [...captures.values()].some((target) => root.contains(target)),
    releaseWithin(root) {
      for (const [pointerId, target] of [...captures]) {
        if (root === target || root.contains(target)) forget(pointerId)
      }
    },
    prune() {
      for (const [pointerId, target] of [...captures]) {
        if (!target.isConnected || !mount.contains(target)) forget(pointerId)
      }
    },
    clear() {
      for (const pointerId of [...captures.keys()]) release(pointerId)
      for (const timer of pendingClicks.values()) {
        document.defaultView!.clearTimeout(timer)
      }
      active.clear()
      clickIntents.clear()
      pendingClicks.clear()
    },
  })
}

export function createDomEventBindings<Action>(): DomEventBindings<Action> {
  const scopes = new Map<string, ReadonlyMap<string, DomEventHandler<Action>>>()
  const handlers = new Map<string, DomEventHandler<Action>>()
  const clearScope = (scope: string): void => {
    const current = scopes.get(scope)
    if (current === undefined) return
    for (const id of current.keys()) handlers.delete(id)
    scopes.delete(scope)
  }
  const setScope = (scope: string, render: DomRender<Action>): void => {
    clearScope(scope)
    scopes.set(scope, render.eventHandlers)
    for (const [id, handler] of render.eventHandlers) handlers.set(id, handler)
  }
  return Object.freeze({
    replace(render: DomRender<Action>) {
      for (const scope of [...scopes.keys()]) clearScope(scope)
      setScope("root", render)
    },
    set(scope: string, render: DomRender<Action>) {
      setScope(scope, render)
    },
    clear(scope: string) {
      clearScope(scope)
    },
    handler(id: string) {
      return handlers.get(id)
    },
  })
}

const EVENT_PREFIXES = Symbol.for("seseragi.dom.eventPrefixes")

/**
 * A mount reads only its own event markers. Another mount inside it, which can
 * belong to another program on the page, needs markers of its own.
 */
function nextEventPrefix(document: Document): string {
  const counter = document as { [EVENT_PREFIXES]?: number }
  const next = counter[EVENT_PREFIXES] ?? 0
  counter[EVENT_PREFIXES] = next + 1
  return `m${next}-`
}

export function createBrowserDom(
  document: Document,
  mounted: () => void,
  instrumentation?: BrowserDomInstrumentation
): BrowserDom {
  const trace = instrumentation?.trace
  const activeTargets = new Set<Element>()
  const disposers = new Set<() => Promise<void>>()
  const nodeIds = new WeakMap<Element, string>()
  let nextMount = 0
  let nextNode = 0
  let nextTrace = 0

  const nodeId = (element: Element): string => {
    const existing = nodeIds.get(element)
    if (existing !== undefined) return existing
    const created = `node-${nextNode}`
    nextNode += 1
    nodeIds.set(element, created)
    return created
  }

  const emit = (createEvent: () => BrowserDomTraceInput): void => {
    if (trace === undefined) return
    const event = createEvent()
    const entry = Object.freeze({
      schema: 1 as const,
      sequence: nextTrace,
      ...event,
    }) as BrowserDomTraceEvent
    nextTrace += 1
    try {
      trace(entry)
    } catch {
      // Development instrumentation cannot change DOM runtime semantics.
    }
  }

  const service: Dom = {
    query(selector) {
      let target: Element | null
      try {
        target = document.querySelector(selector)
      } catch {
        return serviceFailure<DomError>({
          tag: "InvalidSelector",
          value: selector,
        })
      }
      if (target === null) {
        return serviceFailure<DomError>({
          tag: "DomTargetNotFound",
          value: selector,
        })
      }
      return serviceSuccess(createDomTarget(target))
    },
    capturePointer(target, pointerId) {
      const element = domTargetValue(target)
      if (!(element instanceof document.defaultView!.Element)) {
        return serviceFailure<DomError>({
          tag: "DomOperationFailed",
          value: "invalid DOM target",
        })
      }
      if (!element.isConnected) {
        return serviceFailure<DomError>({ tag: "DomTargetRemoved" })
      }
      try {
        element.setPointerCapture(pointerId)
        return serviceSuccess(unit)
      } catch (error) {
        return serviceFailure(domOperationFailure(error))
      }
    },
    releasePointer(target, pointerId) {
      const element = domTargetValue(target)
      if (!(element instanceof document.defaultView!.Element)) {
        return serviceFailure<DomError>({
          tag: "DomOperationFailed",
          value: "invalid DOM target",
        })
      }
      if (!element.isConnected) {
        return serviceFailure<DomError>({ tag: "DomTargetRemoved" })
      }
      try {
        element.releasePointerCapture(pointerId)
        return serviceSuccess(unit)
      } catch (error) {
        return serviceFailure(domOperationFailure(error))
      }
    },
    measure(target) {
      const element = domTargetValue(target)
      if (!(element instanceof document.defaultView!.Element)) {
        return serviceFailure<DomError>({
          tag: "DomOperationFailed",
          value: "invalid DOM target",
        })
      }
      if (!element.isConnected) {
        return serviceFailure<DomError>({ tag: "DomTargetRemoved" })
      }
      return serviceSuccess(rectSnapshot(element.getBoundingClientRect()))
    },
    observeResize<Failure>(
      target: DomTarget,
      callback: (rect: ElementRect) => Promise<ServiceResult<Failure, Unit>>
    ): ServiceResult<DomError, DomObservation<Failure>> {
      const element = domTargetValue(target)
      if (!(element instanceof document.defaultView!.Element)) {
        return serviceFailure<DomError>({
          tag: "DomOperationFailed",
          value: "invalid DOM target",
        })
      }
      if (!element.isConnected) {
        return serviceFailure<DomError>({ tag: "DomTargetRemoved" })
      }
      const ResizeObserver = document.defaultView!.ResizeObserver
      if (ResizeObserver === undefined) {
        return serviceFailure<DomError>({
          tag: "DomOperationFailed",
          value: "ResizeObserver is unavailable",
        })
      }
      let settled = false
      let releaseCancellation: (() => void) | undefined
      let resolveCompletion!: (result: ServiceResult<Failure, Unit>) => void
      let rejectCompletion!: (error: unknown) => void
      const completion = new Promise<ServiceResult<Failure, Unit>>(
        (resolve, reject) => {
          resolveCompletion = resolve
          rejectCompletion = reject
        }
      )
      let callbackQueue = Promise.resolve()
      const observer = new ResizeObserver((entries) => {
        if (settled) return
        const entry = entries.find((candidate) => candidate.target === element)
        if (entry === undefined) return
        const snapshot = rectSnapshot(element.getBoundingClientRect())
        callbackQueue = callbackQueue
          .then(async () => {
            if (settled) return
            const result = await callback(snapshot)
            if (result.kind === "failure") finish(result)
          })
          .catch((error) => {
            // A cancelled callback ends after its observation has.
            if (release()) rejectCompletion(error)
          })
      })
      const release = (): boolean => {
        if (settled) return false
        settled = true
        observer.disconnect()
        releaseCancellation?.()
        releaseCancellation = undefined
        disposers.delete(dispose)
        return true
      }
      const finish = (result: ServiceResult<Failure, Unit>): void => {
        if (release()) resolveCompletion(result)
      }
      const dispose = async (): Promise<void> => {
        finish(serviceSuccess(unit))
        await callbackQueue
      }
      observer.observe(element)
      disposers.add(dispose)
      return serviceSuccess(
        createDomObservation<Failure>(
          Object.freeze({
            awaitResult: () => completion,
            // A callback can disconnect, so this does not wait for it.
            disconnect: async () => finish(serviceSuccess(unit)),
            bindCancellation(release) {
              if (settled) {
                release()
                return
              }
              releaseCancellation?.()
              releaseCancellation = release
            },
          })
        )
      )
    },
    mount<Failure, Action>(
      options: DomOptions,
      target: DomTarget,
      dispatch: DomDispatch<Failure, Action>,
      content: Signal<Html<Action>>
    ): Promise<ServiceResult<DomError, DomMount<Failure>>> {
      const element = domTargetValue(target)
      if (!(element instanceof document.defaultView!.Element)) {
        return Promise.resolve(
          serviceFailure<DomError>({
            tag: "DomOperationFailed",
            value: "invalid DOM target",
          })
        )
      }
      if (activeTargets.has(element)) {
        return Promise.resolve(
          serviceFailure<DomError>({ tag: "DomTargetAlreadyMounted" })
        )
      }
      if (!element.isConnected) {
        return Promise.resolve(
          serviceFailure<DomError>({ tag: "DomTargetRemoved" })
        )
      }
      activeTargets.add(element)
      const mountId = `mount-${nextMount}`
      const eventPrefix = nextEventPrefix(document)
      nextMount += 1

      return new Promise<ServiceResult<DomError, DomMount<Failure>>>(
        (resolveMount, rejectMount) => {
          let resolveCompletion!: (
            result: ServiceResult<DomRuntimeError<Failure>, Unit>
          ) => void
          let rejectCompletion!: (error: unknown) => void
          const completion = new Promise<
            ServiceResult<DomRuntimeError<Failure>, Unit>
          >((resolve, reject) => {
            resolveCompletion = resolve
            rejectCompletion = reject
          })
          let subscription: Subscription | undefined
          let reactiveCleanup: (() => Promise<void>) | undefined
          let settled = false
          let interactive = false
          let release: (() => void) | undefined
          let queuedEvents = 0
          let eventQueue = Promise.resolve()
          let deferredTree: Html<Action> | undefined
          const deferredLeafWrites = new Map<Element, () => void>()
          // What a region renders into a control outlives the content that
          // rendered it: the next one writes only what it changes.
          const deferredControlWrites = new Map<Element, () => void>()
          const selections = new WeakMap<Element, SelectChoice>()
          // Writes the last value of a binding to its control again. One control
          // can have a binding for `value` and another for `checked`, and two
          // regions can attach the same binding, so the key is its binding ID.
          const boundControls = new Map<
            string,
            readonly [ValueControl, () => BrowserDomBindingApplication]
          >()
          const resetTimers = new Set<number>()
          // A render moves focus on its own; no Action comes from that.
          let rendering = false
          let rendered: RenderedTree | undefined
          let initialFailure: DomError | undefined
          let nextReactiveScope = 0
          let activeSubscriptions = 0
          let activeListeners = 0
          const bindings = createDomEventBindings<Action>()
          const ime = createImeInputCoordinator<HTMLElement>()
          const imeTimers = new Map<HTMLElement, number>()
          const pointerLifecycle = createPointerLifecycle(document, element)

          const targetObserver = new document.defaultView!.MutationObserver(
            () => {
              if (!element.isConnected) {
                void finish(
                  serviceFailure({
                    tag: "DomFailure",
                    value: { tag: "DomTargetRemoved" },
                  })
                )
                return
              }
              pointerLifecycle.prune()
            }
          )

          const cleanup = async (applyCleanup = true): Promise<boolean> => {
            if (settled) return false
            settled = true
            interactive = false
            release?.()
            release = undefined
            activeTargets.delete(element)
            disposers.delete(dispose)
            targetObserver.disconnect()
            await reactiveCleanup?.()
            reactiveCleanup = undefined
            if (subscription !== undefined) {
              await unsubscribe(subscription)({})
              subscription = undefined
              activeSubscriptions -= 1
            }
            for (const timer of imeTimers.values()) {
              document.defaultView!.clearTimeout(timer)
            }
            imeTimers.clear()
            for (const timer of resetTimers) {
              document.defaultView!.clearTimeout(timer)
            }
            resetTimers.clear()
            deferredControlWrites.clear()
            deferredLeafWrites.clear()
            ime.reset()
            pointerLifecycle.clear()
            for (const [target, kind, listener, capture] of listeners) {
              target.removeEventListener(kind, listener, capture)
            }
            listeners.length = 0
            activeListeners = 0
            emit(() => ({
              mountId,
              scopeId: "root",
              transactionId: publicationIdForInstrumentation() ?? null,
              activeSubscriptions,
              activeListeners,
              type: "scope",
              operation: "cleanup",
            }))
            if (applyCleanup && options.cleanup.tag === "ClearRenderedDom") {
              element.replaceChildren()
            }
            return true
          }

          const finish = async (
            result: ServiceResult<DomRuntimeError<Failure>, Unit>,
            applyCleanup = true
          ): Promise<void> => {
            if (await cleanup(applyCleanup)) resolveCompletion(result)
          }

          const finishDefect = async (error: unknown): Promise<void> => {
            if (await cleanup()) rejectCompletion(error)
          }

          const enqueue = (action: Action, after?: () => void): void => {
            if (settled) return
            if (queuedEvents >= options.eventCapacity) {
              void finish(
                serviceFailure({
                  tag: "DomFailure",
                  value: {
                    tag: "DomEventQueueOverflow",
                    value: options.eventCapacity,
                  },
                })
              )
              return
            }
            queuedEvents += 1
            eventQueue = eventQueue
              .then(async () => {
                if (settled) return
                const result = await dispatch(action)
                if (result.kind === "failure") {
                  await finish(
                    serviceFailure({
                      tag: "DispatchFailure",
                      value: result.error,
                    })
                  )
                  return
                }
                after?.()
              })
              .catch(finishDefect)
              .finally(() => {
                queuedEvents -= 1
              })
          }

          const listeners: Array<
            readonly [EventTarget, string, EventListener, boolean]
          > = []
          const listen = (
            kind: string,
            listener: EventListener,
            capture = false,
            target: EventTarget = element
          ): void => {
            // Browsers take a wheel listener on `body` as passive by default.
            target.addEventListener(kind, listener, { capture, passive: false })
            listeners.push([target, kind, listener, capture])
            activeListeners += 1
          }

          listen("pointerdown", pointerLifecycle.begin, true)
          listen("pointerup", pointerLifecycle.end, true)
          listen("pointercancel", pointerLifecycle.end, true)
          listen("lostpointercapture", pointerLifecycle.loseCapture, true)
          // A pointer pressed here can be released anywhere on the page.
          for (const kind of ["pointerup", "pointercancel"]) {
            listen(kind, pointerLifecycle.endOutside, true, document)
          }
          listen(
            "click",
            (event) => {
              if (!pointerLifecycle.consumeCompatibilityClick(event)) return
              event.preventDefault()
              event.stopImmediatePropagation()
            },
            true
          )

          listen(
            "change",
            ({ target }) => {
              if ((target as Element).localName !== "select") return
              const select = target as HTMLSelectElement
              const selection = selectChoice(select, selections)
              if (selection !== undefined) selection.chosen = select.value
            },
            true
          )

          // A form outside the root can own a control through `form`.
          listen(
            "reset",
            (event) => {
              // The browser resets the controls after this event, and only
              // when no listener cancels it.
              const timer = document.defaultView!.setTimeout(() => {
                resetTimers.delete(timer)
                if (event.defaultPrevented) return
                for (const [control, write] of [...boundControls.values()]) {
                  if (control.form === event.target) write()
                }
                for (const select of element.querySelectorAll("select")) {
                  if (select.form !== event.target) continue
                  if (selections.get(select)?.bound) continue
                  // The browser does not know the value written on a select.
                  const written = select.getAttribute("value")
                  if (written === null) continue
                  selections.delete(select)
                  selectValue(select, written)
                  selectChoice(select, selections)
                }
              }, 0)
              resetTimers.add(timer)
            },
            true,
            document
          )

          const inputHandler = (
            control: HTMLElement
          ): DomEventHandler<Action> | undefined => {
            const id = control.getAttribute("data-ssrg-event-input")
            if (id === null) return undefined
            const handler = bindings.handler(id)
            return handler?.kind === "input" ? handler : undefined
          }

          const flushDeferredRender = (): void => {
            if (ime.busy()) return
            if (deferredTree !== undefined) {
              const tree = deferredTree
              deferredTree = undefined
              render(tree)
            }
            const writes = [
              ...deferredControlWrites.values(),
              ...deferredLeafWrites.values(),
            ]
            deferredControlWrites.clear()
            deferredLeafWrites.clear()
            for (const write of writes) write()
          }

          const dispatchInput = (
            control: HTMLElement,
            after?: () => void
          ): void => {
            const handler = inputHandler(control)
            if (handler === undefined) {
              after?.()
              return
            }
            try {
              enqueue(messageFromDomEvent(handler, control), after)
            } catch (error) {
              void finishDefect(error)
            }
          }

          const scheduleCompositionCommit = (control: HTMLElement): void => {
            if (imeTimers.has(control)) return
            const timer = document.defaultView!.setTimeout(() => {
              imeTimers.delete(control)
              if (!ime.finalize(control)) return
              dispatchInput(control, flushDeferredRender)
            }, 0)
            imeTimers.set(control, timer)
          }

          const commitCompositions = (): void => {
            const controls = [...ime.targets()].sort((left, right) => {
              if (left === right) return 0
              return left.compareDocumentPosition(right) &
                document.defaultView!.Node.DOCUMENT_POSITION_FOLLOWING
                ? -1
                : 1
            })
            for (const control of controls) {
              const timer = imeTimers.get(control)
              if (timer !== undefined) {
                document.defaultView!.clearTimeout(timer)
                imeTimers.delete(control)
              }
              halfPairs.delete(control)
              if (!ime.commit(control)) continue
              if (!ime.finalize(control)) continue
              dispatchInput(control)
            }
          }

          // Controls that hold the first half of a surrogate pair and wait for
          // the rest. They defer renders as a composition does.
          const halfPairs = new Set<HTMLElement>()
          const commitHalfPair = ({ target }: Event): void => {
            const control = target as HTMLElement
            if (settled || !halfPairs.delete(control)) return
            ime.cancel(control)
            dispatchInput(control, flushDeferredRender)
          }
          // The rest never came. `change` precedes `focusout`, and its own
          // handler must see the input first.
          listen("change", commitHalfPair, true)
          listen("focusout", commitHalfPair, true)

          // Keys whose press an input method took. The release follows the
          // press: it can come after the composition, and a key pressed before
          // the composition can be released during it.
          const composingKeys = new Set<string>()
          const inputMethodTakes = (event: Event): boolean => {
            const { code, key, repeat } = event as globalThis.KeyboardEvent
            // A keyboard on the screen can leave `code` empty.
            const id = code === "" ? `key:${key}` : code
            if (event.type === "keyup") return composingKeys.delete(id)
            // A key held down belongs to whoever took its first press.
            if (repeat)
              return composingKeys.has(id) || nativeKeyIsComposing(event)
            if (nativeKeyIsComposing(event)) {
              composingKeys.add(id)
              return true
            }
            composingKeys.delete(id)
            return false
          }
          // A window that loses focus does not get the release.
          listen(
            "blur",
            () => composingKeys.clear(),
            false,
            document.defaultView!
          )

          for (const {
            nativeKind,
            handlerKind,
            capture,
          } of BROWSER_DOM_EVENT_BINDINGS) {
            const listener: EventListener = (event: Event): void => {
              if (
                (handlerKind === "keydown" || handlerKind === "keyup") &&
                inputMethodTakes(event)
              ) {
                return
              }
              if (settled || !interactive || rendering) return
              const eventTarget = event.target
              if (!(eventTarget instanceof document.defaultView!.Element))
                return
              const path = handlerPath(
                element,
                eventTarget,
                handlerKind,
                event.bubbles,
                bindings
              )
              if (path.length === 0) return
              if (handlerKind === "submit" && ime.busy()) commitCompositions()
              for (const { matched, handler } of path) {
                if (settled) return
                let after =
                  handlerKind === "submit" ? flushDeferredRender : undefined
                if (handlerKind === "input") {
                  const composing = nativeInputIsComposing(event)
                  if (halfPairs.delete(matched) && !composing) {
                    ime.cancel(matched)
                    after = flushDeferredRender
                  }
                  if (!ime.input(matched, composing)) continue
                  if (awaitsPairEnd(matched)) {
                    halfPairs.add(matched)
                    ime.start(matched)
                    continue
                  }
                }
                try {
                  const resolution = resolveDomEvent(handler, matched, event, {
                    activePointerCount: pointerLifecycle.activeCount(),
                  })
                  applyDomEventResolution(
                    event,
                    resolution,
                    (action) => enqueue(action, after),
                    (resolved) => {
                      if (!handlerKind.startsWith("pointer")) return
                      pointerLifecycle.applyControl(event, matched, resolved)
                    }
                  )
                  if (resolution.stopPropagation) return
                } catch (error) {
                  void finishDefect(error)
                  return
                }
              }
            }
            listen(nativeKind, listener, capture)
          }

          // Terminal cleanup runs after the delegated mapper/control listener.
          // This keeps prevent/stop -> explicit control -> enqueue -> fallback
          // release deterministic while still cleaning pointers with no up handler.
          listen("pointerup", pointerLifecycle.finish)
          listen("pointercancel", pointerLifecycle.finish)

          for (const kind of [
            "compositionstart",
            "compositionupdate",
            "compositionend",
          ] as const) {
            const listener: EventListener = (event: Event): void => {
              if (settled || !interactive) return
              const eventTarget = event.target
              if (!(eventTarget instanceof document.defaultView!.Element))
                return
              const matched = eventTarget.closest<HTMLElement>(
                "[data-ssrg-event-input]"
              )
              if (
                matched === null ||
                !element.contains(matched) ||
                inputHandler(matched) === undefined
              ) {
                return
              }
              halfPairs.delete(matched)
              if (kind === "compositionstart") ime.start(matched)
              if (kind === "compositionupdate") ime.update(matched)
              if (kind === "compositionend" && ime.end(matched)) {
                scheduleCompositionCommit(matched)
              }
            }
            listen(kind, listener)
          }

          const dispose = () => finish(serviceSuccess(unit))
          disposers.add(dispose)

          const render = (tree: Html<Action>) => {
            if (settled) return
            if (!element.isConnected) {
              void finish(
                serviceFailure({
                  tag: "DomFailure",
                  value: { tag: "DomTargetRemoved" },
                })
              )
              return
            }
            if (ime.busy()) {
              deferredTree = tree
              return
            }
            deferredTree = undefined
            const snapshot = renderForDom(tree, eventPrefix, true)
            const next = renderedTree(document, snapshot, element)
            const previous = rendered
            rendered = next
            bindings.replace(snapshot)
            rendering = true
            try {
              if (previous !== undefined) {
                const focus = captureFocus(element, document)
                patchTree(element, previous, next, {
                  capturesPointer: pointerLifecycle.capturedWithin,
                  beforeRemove: (node) =>
                    pointerLifecycle.releaseWithin(node as Element),
                })
                restoreFocus(element, focus)
              } else if (options.hydration.tag === "FreshMount") {
                const focus = captureFocus(element, document)
                pointerLifecycle.releaseWithin(element)
                element.replaceChildren(next.fragment.cloneNode(true))
                showSelections(element, next)
                restoreFocus(element, focus)
              } else {
                const mismatch = firstDomMismatch(
                  element.childNodes,
                  next.fragment.childNodes,
                  []
                )
                if (
                  mismatch !== undefined &&
                  options.hydration.tag === "HydrateStrict"
                ) {
                  initialFailure = {
                    tag: "HydrationMismatch",
                    value: mismatch,
                  }
                  return
                }
                const focus = captureFocus(element, document)
                attachHydratedChildren(element, next.fragment)
                showSelections(element, next)
                restoreFocus(element, focus)
              }
            } finally {
              rendering = false
            }
          }

          const attachContentScope = async (
            root: Element,
            value: DomContent<Action>,
            renderInitial: boolean,
            scopeMutations?: MutableDomMutationSummary
          ): Promise<() => Promise<void>> => {
            const scope = `reactive-${nextReactiveScope}`
            nextReactiveScope += 1
            const subscriptions: Subscription[] = []
            const childCleanups = new Set<() => Promise<void>>()
            let disposed = false
            if (renderInitial) {
              const snapshot = renderForDom(
                value.initial,
                `${eventPrefix}${scope}-`
              )
              const expected = domFragment(document, snapshot, root)
              const beforeRemove = (node: Node): void => {
                if (node.nodeType === 1) {
                  pointerLifecycle.releaseWithin(node as Element)
                }
              }
              const selects = renderedSelects(root)
              const showRegionSelection = regionSelection(root, selections)
              const keyed = reconcileKeyedRegionChildren(
                root,
                expected,
                beforeRemove,
                scopeMutations,
                (control, write) => {
                  if (ime.targets().includes(control as HTMLElement)) {
                    deferredControlWrites.set(control, write)
                  } else {
                    deferredControlWrites.delete(control)
                    write()
                  }
                },
                pointerLifecycle.capturedWithin
              )
              if (!keyed) {
                const mismatch = firstDomMismatch(
                  root.childNodes,
                  expected.childNodes,
                  []
                )
                if (mismatch === undefined) {
                  attachHydratedChildren(
                    root,
                    expected,
                    beforeRemove,
                    scopeMutations
                  )
                } else {
                  if (scopeMutations !== undefined) {
                    scopeMutations.inserted += expected.childNodes.length
                    scopeMutations.removed += root.childNodes.length
                    scopeMutations.replaced += 1
                  }
                  pointerLifecycle.releaseWithin(root)
                  root.replaceChildren(expected.cloneNode(true))
                }
              }
              // What the user chose stays unless the select changes.
              for (const [select, rendered] of renderedSelects(root)) {
                const next = select.getAttribute("value")
                if (next === null || selects.get(select) === rendered) continue
                selectValue(select, next)
              }
              showRegionSelection()
              bindings.set(scope, snapshot)
            }

            const disposeScope = async (): Promise<void> => {
              if (disposed) return
              disposed = true
              for (const active of subscriptions.splice(0)) {
                await unsubscribe(active)({})
                activeSubscriptions -= 1
              }
              for (const cleanup of [...childCleanups]) await cleanup()
              childCleanups.clear()
              deferredLeafWrites.forEach((_write, target) => {
                if (root === target || root.contains(target)) {
                  deferredLeafWrites.delete(target)
                }
              })
              if (renderInitial) bindings.clear(scope)
              emit(() => ({
                mountId,
                scopeId: scope,
                transactionId: publicationIdForInstrumentation() ?? null,
                activeSubscriptions,
                activeListeners,
                type: "scope",
                operation: "cleanup",
              }))
            }

            const own = async <Value>(
              bindingId: string,
              binding: DomBinding<Action>,
              target: Element,
              source: Signal<Value>,
              apply: (
                next: Value
              ) =>
                | BrowserDomBindingApplication
                | Promise<BrowserDomBindingApplication>
            ): Promise<void> => {
              const logicalTarget =
                trace === undefined ? undefined : logicalBindingTarget(binding)
              const resolvedTarget =
                trace === undefined
                  ? undefined
                  : resolvedBindingTarget(target, nodeId)
              let attaching = true
              const active = await subscribe(
                (next) => async () => {
                  if (disposed || settled) return unit
                  try {
                    const applied = await apply(next)
                    emit(() => {
                      const mutations =
                        applied === "deferred"
                          ? NO_DOM_MUTATIONS
                          : bindingMutationSummary(applied)
                      return {
                        mountId,
                        scopeId: scope,
                        transactionId:
                          publicationIdForInstrumentation() ?? null,
                        activeSubscriptions,
                        activeListeners,
                        type: "binding-update",
                        bindingId,
                        bindingKind: binding.kind,
                        logicalTarget: logicalTarget!,
                        resolvedTarget: resolvedTarget!,
                        outcome:
                          applied === "deferred"
                            ? "deferred"
                            : hasDomMutations(mutations)
                              ? "write"
                              : "equal-skip",
                        mutations,
                      }
                    })
                  } catch (error) {
                    if (attaching) throw error
                    await finish(
                      serviceFailure({
                        tag: "DomFailure",
                        value: domOperationFailure(error),
                      })
                    )
                  }
                  return unit
                },
                source
              )({})
              attaching = false
              if (disposed || settled) {
                await unsubscribe(active)({})
                return
              }
              subscriptions.push(active)
              activeSubscriptions += 1
            }

            try {
              const resolved = bindingTargets(
                root,
                value.bindings,
                document
              ).map(({ binding, target }, index) => ({
                binding,
                bindingId: `${scope}-binding-${index}`,
                target,
              }))
              for (const { binding, bindingId, target } of resolved) {
                emit(() => ({
                  mountId,
                  scopeId: scope,
                  transactionId: publicationIdForInstrumentation() ?? null,
                  activeSubscriptions,
                  activeListeners,
                  type: "binding-resolved",
                  bindingId,
                  bindingKind: binding.kind,
                  logicalTarget: logicalBindingTarget(binding),
                  resolvedTarget: resolvedBindingTarget(target, nodeId),
                }))
                const watch = <Value>(
                  source: Signal<Value>,
                  apply: (
                    next: Value
                  ) =>
                    | BrowserDomBindingApplication
                    | Promise<BrowserDomBindingApplication>
                ) => own(bindingId, binding, target, source, apply)
                switch (binding.kind) {
                  case "text":
                    await watch(binding.source, (next) => {
                      if (target.textContent === next) return "none"
                      target.textContent = next
                      return "text"
                    })
                    break
                  case "attribute":
                    validateAttributeBindingName(binding.name)
                    await watch(binding.source, (next) => {
                      const value = next.tag === "Nothing" ? null : next.value
                      if (value === null) {
                        if (target.hasAttribute(binding.name)) {
                          target.removeAttribute(binding.name)
                          return "attribute"
                        }
                      } else {
                        return updateAttribute(target, binding.name, value)
                      }
                      return "none"
                    })
                    break
                  case "string-attribute":
                    validateAttributeBindingName(binding.name)
                    await watch(binding.source, (next) =>
                      updateAttribute(target, binding.name, next)
                    )
                    break
                  case "number-attribute":
                    validateAttributeBindingName(binding.name)
                    await watch(binding.source, (next) => {
                      if (!Number.isFinite(next)) {
                        throw new TypeError(
                          `reactive DOM attribute ${binding.name} must be a finite number`
                        )
                      }
                      return updateAttribute(target, binding.name, String(next))
                    })
                    break
                  case "boolean-attribute":
                    validateAttributeBindingName(binding.name)
                    await watch(binding.source, (next) => {
                      if (next) {
                        if (!target.hasAttribute(binding.name)) {
                          target.setAttribute(binding.name, "")
                          return "attribute"
                        }
                      } else if (target.hasAttribute(binding.name)) {
                        target.removeAttribute(binding.name)
                        return "attribute"
                      }
                      return "none"
                    })
                    break
                  case "aria-boolean":
                    validateAttributeBindingName(binding.name)
                    await watch(binding.source, (next) => {
                      return updateAttribute(target, binding.name, String(next))
                    })
                    break
                  case "value": {
                    const control = valueControl(target, document)
                    childCleanups.add(async () => {
                      selections.delete(control)
                      boundControls.delete(bindingId)
                    })
                    await watch(binding.source, (next) => {
                      const write = () => {
                        const wrote = updateControlValue(
                          control,
                          next,
                          document
                        )
                        selections.set(control, {
                          bound: true,
                          wanted: next,
                          chosen: control.value === next ? next : undefined,
                        })
                        return wrote
                      }
                      const apply = (): BrowserDomBindingApplication => {
                        if (ime.targets().includes(control)) {
                          deferredLeafWrites.set(control, write)
                          return "deferred"
                        }
                        deferredLeafWrites.delete(control)
                        return write() ? "property" : "none"
                      }
                      boundControls.set(bindingId, [control, apply])
                      return apply()
                    })
                    break
                  }
                  case "checked": {
                    const control = checkedControl(target, document)
                    childCleanups.add(async () => {
                      boundControls.delete(bindingId)
                    })
                    await watch(binding.source, (next) => {
                      const apply = (): BrowserDomBindingApplication => {
                        if (control.checked === next) return "none"
                        control.checked = next
                        return "property"
                      }
                      boundControls.set(bindingId, [control, apply])
                      return apply()
                    })
                    break
                  }
                  case "style": {
                    const property = stylePropertyName(binding.name)
                    const styled = styleTarget(target, document)
                    await watch(binding.source, (next) => {
                      const value = next.tag === "Nothing" ? "" : next.value
                      if (styled.style.getPropertyValue(property) === value) {
                        return "none"
                      }
                      if (next.tag === "Nothing") {
                        styled.style.removeProperty(property)
                      } else {
                        styled.style.setProperty(property, next.value)
                      }
                      return "style"
                    })
                    break
                  }
                  case "region": {
                    let childCleanup: (() => Promise<void>) | undefined
                    const cleanupChild = async (): Promise<void> => {
                      const cleanup = childCleanup
                      childCleanup = undefined
                      if (cleanup !== undefined) await cleanup()
                    }
                    childCleanups.add(cleanupChild)
                    await watch(binding.source, async (next) => {
                      await cleanupChild()
                      if (disposed || settled) return "none"
                      const mutations =
                        trace === undefined ? undefined : mutableDomMutations()
                      childCleanup = await attachContentScope(
                        target,
                        next,
                        true,
                        mutations
                      )
                      return mutations === undefined
                        ? NO_DOM_MUTATIONS
                        : freezeDomMutations(mutations)
                    })
                    break
                  }
                }
              }
              emit(() => ({
                mountId,
                scopeId: scope,
                transactionId: publicationIdForInstrumentation() ?? null,
                activeSubscriptions,
                activeListeners,
                type: "scope",
                operation: "attach",
              }))
              return disposeScope
            } catch (error) {
              await disposeScope()
              throw error
            }
          }

          void Promise.resolve(
            subscribe(
              (tree) => () => {
                render(tree)
                return unit
              },
              content
            )({})
          )
            .then(async (activeSubscription) => {
              subscription = activeSubscription
              activeSubscriptions += 1
              emit(() => ({
                mountId,
                scopeId: "root",
                transactionId: publicationIdForInstrumentation() ?? null,
                activeSubscriptions,
                activeListeners,
                type: "scope",
                operation: "attach",
              }))
              if (settled) {
                await unsubscribe(activeSubscription)({})
                subscription = undefined
                activeSubscriptions -= 1
                emit(() => ({
                  mountId,
                  scopeId: "root",
                  transactionId: publicationIdForInstrumentation() ?? null,
                  activeSubscriptions,
                  activeListeners,
                  type: "scope",
                  operation: "cleanup",
                }))
                return
              }
              if (initialFailure !== undefined) {
                await finish(serviceSuccess(unit), false)
                resolveMount(serviceFailure(initialFailure))
                return
              }
              interactive = true
              targetObserver.observe(document, {
                childList: true,
                subtree: true,
              })
              mounted()
              resolveMount(
                serviceSuccess(
                  createDomMount<Failure>(
                    Object.freeze({
                      awaitResult: () => completion,
                      unmount: async () => {
                        await finish(serviceSuccess(unit))
                      },
                      bindRelease(next) {
                        if (settled) next()
                        else release = next
                      },
                      async attachContent(value) {
                        if (reactiveCleanup !== undefined) {
                          return serviceFailure({
                            tag: "DomOperationFailed",
                            value: "reactive content is already attached",
                          })
                        }
                        if (settled || !element.isConnected) {
                          return serviceFailure({ tag: "DomTargetRemoved" })
                        }
                        try {
                          reactiveCleanup = await attachContentScope(
                            element,
                            value as DomContent<Action>,
                            false
                          )
                          return serviceSuccess(unit)
                        } catch (error) {
                          return serviceFailure(domOperationFailure(error))
                        }
                      },
                    })
                  )
                )
              )
            })
            .catch(async (error) => {
              await cleanup()
              rejectMount(error)
            })
        }
      )
    },
  }

  return Object.freeze({
    service,
    async dispose() {
      await Promise.all([...disposers].map((dispose) => dispose()))
    },
  })
}

type DomMismatch = Readonly<{
  readonly path: readonly number[]
  readonly expected: string
  readonly actual: string
}>

function domOperationFailure(error: unknown): DomError {
  return {
    tag: "DomOperationFailed",
    value: error instanceof Error ? error.message : String(error),
  }
}

function rectSnapshot(rect: DOMRectReadOnly): ElementRect {
  return Object.freeze({
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
    top: rect.top,
    right: rect.right,
    bottom: rect.bottom,
    left: rect.left,
  })
}

/**
 * The target of each binding. Nothing changes the DOM in between, so the
 * referenced elements are collected once for all of them.
 */
function bindingTargets<Action>(
  root: Element,
  bindings: ReadonlyArray<DomBinding<Action>>,
  document: Document
): ReadonlyArray<Readonly<{ binding: DomBinding<Action>; target: Element }>> {
  let referenced: ReadonlyMap<string, ReadonlyArray<Element>> | undefined
  const referencedElements = (id: string): ReadonlyArray<Element> => {
    referenced ??= elementsByReference(root)
    return referenced.get(id) ?? []
  }
  return bindings.map((binding) => ({
    binding,
    target: bindingTarget(root, binding, document, referencedElements),
  }))
}

function elementsByReference(
  root: Element
): ReadonlyMap<string, ReadonlyArray<Element>> {
  const elements = new Map<string, Element[]>()
  for (const element of root.querySelectorAll("[data-ssrg-ref]")) {
    const id = element.getAttribute("data-ssrg-ref")!
    const same = elements.get(id)
    if (same === undefined) elements.set(id, [element])
    else same.push(element)
  }
  return elements
}

function bindingTarget(
  root: Element,
  binding: DomBinding<unknown>,
  document: Document,
  referencedElements: (id: string) => ReadonlyArray<Element>
): Element {
  let description: string
  let matches: ReadonlyArray<Element>
  if (binding.reference === undefined) {
    description = `selector ${binding.selector}`
    try {
      matches = [...root.querySelectorAll(binding.selector)]
    } catch {
      throw new Error(`invalid reactive DOM selector ${binding.selector}`)
    }
  } else {
    const id = elementRefId(binding.reference)
    description = `ElementRef(${JSON.stringify(id)})`
    matches = referencedElements(id)
  }
  if (matches.length !== 1) {
    throw new Error(
      `reactive DOM target ${description} matched ${matches.length} elements`
    )
  }
  const target = matches[0]
  if (!(target instanceof document.defaultView!.Element)) {
    throw new Error(`reactive DOM target ${description} is not an Element`)
  }
  if ("expectation" in binding && binding.expectation !== undefined) {
    validateBindingElement(target, binding.expectation)
  }
  return target
}

function validateBindingElement(
  target: Element,
  expectation: Readonly<{
    readonly namespace?: "html" | "svg"
    readonly tags?: ReadonlyArray<string>
  }>
): void {
  const namespace =
    target.namespaceURI === "http://www.w3.org/2000/svg" ? "svg" : "html"
  if (
    expectation.namespace !== undefined &&
    expectation.namespace !== namespace
  ) {
    throw new Error(
      `reactive DOM target requires ${expectation.namespace} but found ${namespace}`
    )
  }
  if (
    expectation.tags !== undefined &&
    !expectation.tags.includes(target.localName)
  ) {
    throw new Error(
      `reactive DOM target requires ${expectation.tags.join(" or ")} but found ${target.localName}`
    )
  }
}

function validateAttributeBindingName(name: string): void {
  const normalized = name.toLowerCase()
  if (
    !/^[A-Za-z_:][A-Za-z0-9_.:-]*$/.test(name) ||
    normalized.startsWith("on") ||
    normalized === "srcdoc" ||
    normalized === "data-ssrg" ||
    normalized.startsWith("data-ssrg-")
  ) {
    throw new Error(`invalid reactive DOM attribute ${name}`)
  }
}

function updateAttribute(
  target: Element,
  name: string,
  value: string
): BrowserDomBindingApplication {
  if (validateAttributeValue(name, value).tag === "Left") {
    throw new TypeError(`unsafe reactive DOM attribute ${name}`)
  }
  if (target.getAttribute(name) === value) return "none"
  target.setAttribute(name, value)
  return "attribute"
}

/** Takes the names of `html.style` as well as those of CSS. */
function stylePropertyName(name: string): string {
  if (!/^(?:--[A-Za-z0-9_-]+|[A-Za-z-][A-Za-z0-9-]*)$/.test(name)) {
    throw new Error(`invalid reactive DOM style property ${name}`)
  }
  // CSS ignores case, so `COLOR` and `Background-Color` are its names already.
  return /^[a-z]/.test(name) && !name.includes("-") ? camelToKebab(name) : name
}

type ValueControl = HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement

function valueControl(target: Element, document: Document): ValueControl {
  const view = document.defaultView!
  if (
    target instanceof view.HTMLInputElement ||
    target instanceof view.HTMLTextAreaElement ||
    target instanceof view.HTMLSelectElement
  ) {
    return target
  }
  throw new Error("bindValue requires an input, textarea, or select")
}

function checkedControl(target: Element, document: Document): HTMLInputElement {
  if (target instanceof document.defaultView!.HTMLInputElement) return target
  throw new Error("bindChecked requires an input")
}

function styleTarget(
  target: Element,
  document: Document
): Element & ElementCSSInlineStyle {
  const view = document.defaultView!
  if (target instanceof view.HTMLElement || target instanceof view.SVGElement) {
    return target as Element & ElementCSSInlineStyle
  }
  throw new Error("bindStyle requires an HTML or SVG element")
}

/** Whether the only broken text is half a pair just typed before the caret. */
function awaitsPairEnd(target: Element): boolean {
  const control = target as HTMLInputElement
  const { value, selectionStart: caret } = control
  if (caret === null || caret === 0 || isScalarText(value)) return false
  if (caret !== control.selectionEnd || !control.matches(":focus")) return false
  return (
    /[\uD800-\uDBFF]/.test(value.charAt(caret - 1)) &&
    isScalarText(value.slice(0, caret - 1) + value.slice(caret))
  )
}

function updateControlValue(
  control: ValueControl,
  value: string,
  document: Document
): boolean {
  if (control.value === value) return false
  const selectable =
    control instanceof document.defaultView!.HTMLInputElement ||
    control instanceof document.defaultView!.HTMLTextAreaElement
  const focused = document.activeElement === control
  const start = selectable ? control.selectionStart : null
  const end = selectable ? control.selectionEnd : null
  const direction = selectable ? control.selectionDirection : null
  control.value = value
  if (!focused || !selectable || start === null || end === null) return true
  const limit = value.length
  try {
    control.setSelectionRange(
      Math.min(start, limit),
      Math.min(end, limit),
      direction ?? undefined
    )
  } catch {
    // Checked and non-text controls do not expose a text selection.
  }
  return true
}

function domFragment<Action>(
  document: Document,
  render: DomRender<Action>,
  context: Element
): DocumentFragment {
  if (context.namespaceURI === "http://www.w3.org/2000/svg") {
    const container = document.createElementNS(
      "http://www.w3.org/2000/svg",
      "svg"
    )
    container.innerHTML = render.html
    const fragment = document.createDocumentFragment()
    fragment.append(...container.childNodes)
    return fragment
  }
  const template = document.createElement("template")
  template.innerHTML = render.html
  return template.content
}

const DOM_KEY_ATTRIBUTE = "data-ssrg-key"

type KeyedRegionChild = Readonly<{
  readonly key: string
  readonly node: Element
}>

function keyedRegionChildren(
  expected: Node
): readonly KeyedRegionChild[] | undefined {
  const children = [...expected.childNodes]
  const keyedCount = children.filter(
    (child) =>
      child.nodeType === 1 && (child as Element).hasAttribute(DOM_KEY_ATTRIBUTE)
  ).length
  if (keyedCount === 0) return undefined
  if (keyedCount !== children.length) {
    throw new TypeError(
      "keyed DOM region cannot mix keyed and unkeyed direct children"
    )
  }

  const keys = new Set<string>()
  return children.map((child) => {
    const node = child as Element
    const key = node.getAttribute(DOM_KEY_ATTRIBUTE) ?? ""
    if (key.length === 0) {
      throw new TypeError("keyed DOM region keys must be non-empty Strings")
    }
    if (keys.has(key)) {
      throw new TypeError(
        `keyed DOM region has duplicate key ${JSON.stringify(key)}`
      )
    }
    keys.add(key)
    return Object.freeze({ key, node })
  })
}

/** Reconcile only region-local keyed siblings; nested trees stay positional. */
function reconcileKeyedRegionChildren(
  actual: Element,
  expected: DocumentFragment,
  beforeRemove: (node: Node) => void,
  mutations: MutableDomMutationSummary | undefined,
  writeControl: ControlWriter,
  capturesPointer: (element: Element) => boolean
): boolean {
  const expectedChildren = keyedRegionChildren(expected)
  if (expectedChildren === undefined) return false

  const actualByKey = new Map<string, Element>()
  for (const child of [...actual.childNodes]) {
    if (child.nodeType !== 1) continue
    const element = child as Element
    const key = element.getAttribute(DOM_KEY_ATTRIBUTE)
    if (key === null) continue
    if (actualByKey.has(key)) {
      throw new TypeError(
        `managed keyed DOM region has duplicate key ${JSON.stringify(key)}`
      )
    }
    actualByKey.set(key, element)
  }

  const retained = expectedChildren.map(({ key, node }) => {
    const candidate = actualByKey.get(key)
    return candidate !== undefined && sameDomNodeKind(candidate, node)
      ? candidate
      : undefined
  })
  if (mutations !== undefined) {
    expectedChildren.forEach(({ key }, index) => {
      if (retained[index] === undefined && actualByKey.has(key)) {
        mutations.replaced += 1
      }
    })
  }
  const kept = new Set<Node | undefined>(retained)
  // Removed first, so that what stays does not move over what goes.
  for (const child of [...actual.childNodes]) {
    if (kept.has(child)) continue
    beforeRemove(child)
    child.remove()
    if (mutations !== undefined) mutations.removed += 1
  }

  // Moving an element takes its pointer capture and its focus, so its
  // siblings move instead. A drag comes first: it blurs what had the focus,
  // unless it began inside it.
  const active = actual.ownerDocument.activeElement
  const fixed =
    retained.find((node) => node !== undefined && capturesPointer(node)) ??
    retained.find((node) => node?.contains(active))
  let cursor = actual.firstChild
  expectedChildren.forEach(({ node: expectedChild }, index) => {
    const candidate = retained[index]
    const next = candidate ?? expectedChild.cloneNode(true)
    if (candidate !== undefined) {
      reconcileElement(
        candidate,
        expectedChild,
        beforeRemove,
        mutations,
        writeControl
      )
    }
    if (next === fixed) {
      let after = next.nextSibling
      while (cursor !== null && cursor !== next) {
        const sibling: ChildNode | null = cursor.nextSibling
        actual.insertBefore(cursor, after)
        if (mutations !== undefined) mutations.moved += 1
        after = cursor.nextSibling
        cursor = sibling
      }
    } else if (next !== cursor) {
      actual.insertBefore(next, cursor)
      if (mutations !== undefined) {
        if (candidate !== undefined) mutations.moved += 1
        else mutations.inserted += 1
      }
    }
    cursor = next.nextSibling
  })
  return true
}

function firstDomMismatch(
  actual: NodeListOf<ChildNode> | NodeList,
  expected: NodeListOf<ChildNode> | NodeList,
  path: readonly number[]
): DomMismatch | undefined {
  const length = Math.max(actual.length, expected.length)
  for (let index = 0; index < length; index += 1) {
    const mismatch = nodeMismatch(actual.item(index), expected.item(index), [
      ...path,
      index,
    ])
    if (mismatch !== undefined) return mismatch
  }
  return undefined
}

function nodeMismatch(
  actual: Node | null,
  expected: Node | null,
  path: readonly number[]
): DomMismatch | undefined {
  if (actual === null || expected === null) {
    return Object.freeze({
      path,
      expected: describeNode(expected),
      actual: describeNode(actual),
    })
  }
  if (actual.nodeType !== expected.nodeType) {
    return Object.freeze({
      path,
      expected: describeNode(expected),
      actual: describeNode(actual),
    })
  }
  if (actual.nodeType === 3) {
    return actual.nodeValue === expected.nodeValue
      ? undefined
      : Object.freeze({
          path,
          expected: describeNode(expected),
          actual: describeNode(actual),
        })
  }
  if (actual.nodeType !== 1 || expected.nodeType !== 1) {
    return actual.nodeValue === expected.nodeValue
      ? undefined
      : Object.freeze({
          path,
          expected: describeNode(expected),
          actual: describeNode(actual),
        })
  }
  const actualElement = actual as Element
  const expectedElement = expected as Element
  if (
    actualElement.localName !== expectedElement.localName ||
    actualElement.namespaceURI !== expectedElement.namespaceURI ||
    !sameDomAttributes(actualElement, expectedElement)
  ) {
    return Object.freeze({
      path,
      expected: describeNode(expected),
      actual: describeNode(actual),
    })
  }
  return firstDomMismatch(
    actualElement.childNodes,
    expectedElement.childNodes,
    path
  )
}

function sameDomAttributes(actual: Element, expected: Element): boolean {
  const actualAttributes = comparableAttributes(actual)
  const expectedAttributes = comparableAttributes(expected)
  if (actualAttributes.size !== expectedAttributes.size) return false
  for (const [name, value] of expectedAttributes) {
    if (actualAttributes.get(name) !== value) return false
  }
  return true
}

function comparableAttributes(element: Element): ReadonlyMap<string, string> {
  return new Map(
    [...element.attributes]
      .filter(
        ({ name }) =>
          !name.startsWith("data-ssrg-event-") &&
          name !== "data-ssrg-ref" &&
          name !== DOM_KEY_ATTRIBUTE
      )
      .map(({ name, value }) => [name, value])
  )
}

function describeNode(node: Node | null): string {
  if (node === null) return "missing"
  if (node.nodeType === 3) return JSON.stringify(node.nodeValue ?? "")
  if (node.nodeType === 1) return (node as Element).outerHTML
  return node.nodeName
}

/** Identity-preserving attachment for matching hydration and local regions. */
function attachHydratedChildren(
  actual: Node,
  expected: Node,
  beforeRemove: (node: Node) => void = () => {},
  mutations?: MutableDomMutationSummary,
  writeControl: ControlWriter = (_control, write) => write()
): void {
  let index = 0
  while (index < expected.childNodes.length) {
    const expectedChild = expected.childNodes.item(index)
    const actualChild = actual.childNodes.item(index)
    if (actualChild === null) {
      actual.appendChild(expectedChild.cloneNode(true))
      if (mutations !== undefined) mutations.inserted += 1
      index += 1
      continue
    }
    if (!sameDomNodeKind(actualChild, expectedChild)) {
      beforeRemove(actualChild)
      actual.replaceChild(expectedChild.cloneNode(true), actualChild)
      if (mutations !== undefined) {
        mutations.inserted += 1
        mutations.removed += 1
        mutations.replaced += 1
      }
      index += 1
      continue
    }
    if (actualChild.nodeType === 3) {
      if (actualChild.nodeValue !== expectedChild.nodeValue) {
        actualChild.nodeValue = expectedChild.nodeValue
        if (mutations !== undefined) mutations.text += 1
      }
      index += 1
      continue
    }
    if (actualChild.nodeType === 1 && expectedChild.nodeType === 1) {
      reconcileElement(
        actualChild as Element,
        expectedChild as Element,
        beforeRemove,
        mutations,
        writeControl
      )
    }
    index += 1
  }
  while (actual.childNodes.length > expected.childNodes.length) {
    const child = actual.lastChild
    if (child === null) break
    beforeRemove(child)
    child.remove()
    if (mutations !== undefined) mutations.removed += 1
  }
}

function sameDomNodeKind(actual: Node, expected: Node): boolean {
  if (actual.nodeType !== expected.nodeType) return false
  if (actual.nodeType !== 1 || expected.nodeType !== 1) return true
  const actualElement = actual as Element
  const expectedElement = expected as Element
  return (
    actualElement.localName === expectedElement.localName &&
    actualElement.namespaceURI === expectedElement.namespaceURI
  )
}

// Runs a write to what a control shows, now or once its composition ends.
type ControlWriter = (control: Element, write: () => void) => void

function reconcileElement(
  actual: Element,
  expected: Element,
  beforeRemove: (node: Node) => void,
  mutations: MutableDomMutationSummary | undefined,
  writeControl: ControlWriter
): void {
  // Once a user has edited a control, its attributes and text no longer
  // change what it shows. What the user edited stays unless these change.
  const shown = renderedControlState(actual)
  reconcileAttributes(actual, expected, mutations)
  attachHydratedChildren(
    actual,
    expected,
    beforeRemove,
    mutations,
    writeControl
  )
  const next = renderedControlState(expected)
  if (shown === undefined || next === undefined || shown === next) return
  writeControl(actual, () => showControlState(actual, next))
}

// The value, or whether it is chosen, that the rendered HTML gives a control.
function renderedControlState(element: Element): string | boolean | undefined {
  if (element.namespaceURI !== "http://www.w3.org/1999/xhtml") return undefined
  switch (element.localName) {
    case "textarea":
      return element.textContent ?? ""
    case "option":
      return element.hasAttribute("selected")
    case "input":
      switch ((element as HTMLInputElement).type) {
        case "checkbox":
        case "radio":
          return element.hasAttribute("checked")
        case "file":
          return undefined
        default:
          return element.getAttribute("value") ?? ""
      }
    default:
      return undefined
  }
}

function showControlState(element: Element, state: string | boolean): void {
  if (typeof state === "string") {
    updateControlValue(
      element as HTMLInputElement | HTMLTextAreaElement,
      state,
      element.ownerDocument
    )
  } else if (element.localName === "option") {
    const option = element as HTMLOptionElement
    if (option.selected !== state) option.selected = state
  } else {
    const input = element as HTMLInputElement
    if (input.checked !== state) input.checked = state
  }
}

function reconcileAttributes(
  actual: Element,
  expected: Element,
  mutations?: MutableDomMutationSummary
): void {
  const expectedNames = new Set<string>()
  for (const { name, value } of [...expected.attributes]) {
    expectedNames.add(name)
    if (actual.getAttribute(name) !== value) {
      actual.setAttribute(name, value)
      if (mutations !== undefined) mutations.attribute += 1
    }
  }
  for (const { name } of [...actual.attributes]) {
    if (!expectedNames.has(name)) {
      actual.removeAttribute(name)
      if (mutations !== undefined) mutations.attribute += 1
    }
  }
}

/** A rendered Html tree, and the state it writes that its HTML cannot show. */
type RenderedTree = Readonly<{
  readonly fragment: DocumentFragment
  readonly written: ReadonlyMap<Element, string>
}>

function renderedTree<Action>(
  document: Document,
  render: DomRender<Action>,
  context: Element
): RenderedTree {
  const fragment = domFragment(document, render, context)
  const written = new Map<Element, string>()
  for (const element of fragment.querySelectorAll(
    `[${DOM_WRITTEN_ATTRIBUTE}]`
  )) {
    written.set(element, element.getAttribute(DOM_WRITTEN_ATTRIBUTE)!)
    element.removeAttribute(DOM_WRITTEN_ATTRIBUTE)
  }
  return Object.freeze({ fragment, written })
}

function writesState(
  tree: RenderedTree,
  element: Element,
  name: string
): boolean {
  return element.hasAttribute(name) || tree.written.get(element) === name
}

type TreePatch = Readonly<{
  readonly previous: RenderedTree
  readonly next: RenderedTree
  readonly capturesPointer: (element: Element) => boolean
  readonly beforeRemove: (node: Node) => void
  /** State to show once every element, attribute and option is in place. */
  readonly states: Array<() => void>
}>

/**
 * Turn what `previous` rendered into `next`, keeping each element that both
 * have. Attributes that neither writes belong to the browser or the user.
 */
function patchTree(
  root: Element,
  previous: RenderedTree,
  next: RenderedTree,
  pointer: Pick<TreePatch, "capturesPointer" | "beforeRemove">
): void {
  const patch: TreePatch = { previous, next, ...pointer, states: [] }
  patchChildren(root, previous.fragment, next.fragment, patch)
  for (const show of patch.states) show()
}

function patchChildren(
  actual: Node,
  previous: Node,
  next: Node,
  patch: TreePatch
): void {
  const actualChildren = [...actual.childNodes]
  const previousChildren = [...previous.childNodes]
  const nextChildren = [...next.childNodes]
  // Something else changed these children, so none of them can be trusted.
  const intact =
    actualChildren.length === previousChildren.length &&
    actualChildren.every((child, index) =>
      sameDomNodeKind(child, previousChildren[index]!)
    )
  // By key where all siblings have their own key, and by position elsewhere.
  const previousKeys = siblingKeys(previousChildren)
  const byKey = siblingKeys(nextChildren) !== undefined
  const matches = nextChildren.map((child, index) => {
    if (!intact) return -1
    const match =
      byKey && previousKeys !== undefined
        ? (previousKeys.get(domKey(child)!) ?? -1)
        : index
    const candidate = previousChildren[match]
    return candidate !== undefined && keepsNode(candidate, child) ? match : -1
  })

  const kept = new Set(matches)
  actualChildren.forEach((child, index) => {
    if (kept.has(index)) return
    patch.beforeRemove(child)
    child.remove()
  })

  // Moving an element takes its pointer capture and its focus, so its
  // siblings move instead.
  const retained = matches.map((match) => actualChildren[match])
  const active = actual.ownerDocument?.activeElement ?? null
  const fixed =
    retained.find(
      (node) => node?.nodeType === 1 && patch.capturesPointer(node as Element)
    ) ??
    (active === null
      ? undefined
      : retained.find((node) => node?.contains(active)))
  let cursor = actual.firstChild
  nextChildren.forEach((nextChild, index) => {
    const candidate = retained[index]
    const node = candidate ?? nextChild.cloneNode(true)
    if (candidate === undefined) {
      if (nextChild.nodeType === 1) {
        showInsertedSelections(node as Element, nextChild as Element, patch)
      }
    } else {
      patchNode(candidate, previousChildren[matches[index]!]!, nextChild, patch)
    }
    if (node === fixed) {
      let after = node.nextSibling
      while (cursor !== null && cursor !== node) {
        const sibling: ChildNode | null = cursor.nextSibling
        actual.insertBefore(cursor, after)
        after = cursor.nextSibling
        cursor = sibling
      }
    } else if (node !== cursor) {
      actual.insertBefore(node, cursor)
    }
    cursor = node.nextSibling
  })
}

function domKey(node: Node): string | null {
  return node.nodeType === 1
    ? (node as Element).getAttribute(DOM_KEY_ATTRIBUTE)
    : null
}

function siblingKeys(
  siblings: readonly Node[]
): ReadonlyMap<string, number> | undefined {
  const keys = new Map<string, number>()
  for (const [index, sibling] of siblings.entries()) {
    const key = domKey(sibling)
    if (key === null || keys.has(key)) return undefined
    keys.set(key, index)
  }
  return keys
}

/** Whether the node on the page for `previous` goes on as `next`. */
function keepsNode(previous: Node, next: Node): boolean {
  if (!sameDomNodeKind(previous, next)) return false
  if (previous.nodeType !== 1) return true
  const before = previous as Element
  const after = next as Element
  // The children of a template are not among its child nodes.
  if (after.localName === "template") return false
  return (
    domKey(before) === domKey(after) &&
    before.getAttribute("id") === after.getAttribute("id") &&
    (after.localName !== "input" ||
      before.getAttribute("type") === after.getAttribute("type"))
  )
}

function patchNode(
  actual: Node,
  previous: Node,
  next: Node,
  patch: TreePatch
): void {
  if (next.nodeType !== 1) {
    if (actual.nodeValue !== next.nodeValue) actual.nodeValue = next.nodeValue
    return
  }
  const element = actual as Element
  const before = previous as Element
  const after = next as Element
  for (const attribute of [...after.attributes]) {
    if (before.getAttribute(attribute.name) !== attribute.value) {
      element.setAttributeNode(attribute.cloneNode() as Attr)
    }
  }
  for (const { name } of [...before.attributes]) {
    if (!after.hasAttribute(name)) element.removeAttribute(name)
  }
  patchChildren(element, before, after, patch)
  patch.states.push(() => showWrittenState(element, before, after, patch))
}

/** Undo what the user did to state that the program writes. */
function showWrittenState(
  actual: Element,
  before: Element,
  after: Element,
  { previous, next }: TreePatch
): void {
  if (after.namespaceURI !== "http://www.w3.org/1999/xhtml") return
  const wrote = (name: string) => writesState(previous, before, name)
  const writes = (name: string) => writesState(next, after, name)
  switch (after.localName) {
    case "details":
    case "dialog":
      if (writes("open")) {
        const open = after.hasAttribute("open")
        if (actual.hasAttribute("open") !== open) {
          actual.toggleAttribute("open", open)
        }
      }
      return
    case "textarea":
      if (writes("value") || wrote("value")) {
        showControlState(actual, after.textContent ?? "")
      }
      return
    case "select":
      showSelection(actual as HTMLSelectElement, after, next)
      return
    case "input":
      switch ((after as HTMLInputElement).type) {
        case "checkbox":
        case "radio":
          if (writes("checked") || wrote("checked")) {
            showControlState(actual, after.hasAttribute("checked"))
          }
          return
        // Their value is only the attribute.
        case "button":
        case "file":
        case "hidden":
        case "image":
        case "reset":
        case "submit":
          return
        default:
          if (writes("value") || wrote("value")) {
            showControlState(actual, after.getAttribute("value") ?? "")
          }
      }
  }
}

function showSelection(
  actual: HTMLSelectElement,
  after: Element,
  tree: RenderedTree
): void {
  const options = [...actual.options]
  const value = after.getAttribute("value")
  if (value !== null) {
    selectValue(actual, value)
    return
  }
  const rendered = [...after.querySelectorAll("option")]
  if (rendered.length !== options.length) return
  if (actual.multiple) {
    rendered.forEach((option, index) => {
      if (writesState(tree, option, "selected")) {
        showControlState(options[index]!, option.hasAttribute("selected"))
      }
    })
    return
  }
  // The last selected option wins, as when the browser reads the HTML.
  const selected = rendered
    .filter((option) => option.hasAttribute("selected"))
    .at(-1)
  if (selected !== undefined) {
    showControlState(options[rendered.indexOf(selected)]!, true)
    return
  }
  const shown = rendered[actual.selectedIndex]
  if (shown === undefined || !writesState(tree, shown, "selected")) return
  actual.selectedIndex =
    actual.size > 1 ? -1 : options.findIndex((option) => !option.disabled)
}

function selectValue(select: HTMLSelectElement, value: string): void {
  if (
    select.value !== value &&
    [...select.options].some((option) => option.value === value)
  ) {
    select.value = value
  }
}

type SelectChoice = {
  /** Whether `wanted` comes from a binding. */
  readonly bound: boolean
  /** The value of the binding, or else the `value` that the content writes. */
  readonly wanted: string
  /** What the user chose, or `wanted` once the select shows it. */
  chosen: string | undefined
}

/** What `select` shows; a written `value` that changed starts a new choice. */
function selectChoice(
  select: HTMLSelectElement,
  selections: WeakMap<Element, SelectChoice>
): SelectChoice | undefined {
  const known = selections.get(select)
  const written = select.getAttribute("value")
  if (known?.bound || known?.wanted === (written ?? undefined)) return known
  if (written === null) {
    selections.delete(select)
    return undefined
  }
  const choice: SelectChoice = {
    bound: false,
    wanted: written,
    chosen:
      known === undefined && select.value === written ? written : undefined,
  }
  selections.set(select, choice)
  return choice
}

/**
 * For a region that owns the options of a select. A choice stays while the
 * new options have it. Without one, the select shows `wanted` as soon as it is
 * among the options; the option that the browser picks meanwhile is no choice.
 */
function regionSelection(
  root: Element,
  selections: WeakMap<Element, SelectChoice>
): () => void {
  const select = root.closest("select")
  if (select === null) return () => {}
  const shown = select.selectedIndex === -1 ? undefined : select.value
  const selection = selectChoice(select, selections)
  if (selection === undefined) return () => {}
  if (shown !== undefined && select.multiple) return () => {}
  return () => {
    // The options may be gone by now when the content around them is new.
    const kept =
      selection.chosen === undefined ? undefined : (shown ?? selection.chosen)
    if (kept !== undefined) {
      selectValue(select, kept)
      if (select.value === kept) return
    }
    selectValue(select, selection.wanted)
    selection.chosen =
      select.value === selection.wanted ? selection.wanted : undefined
  }
}

/** The HTML that decides what each select under `root` shows. */
function renderedSelects(
  root: Element
): ReadonlyMap<HTMLSelectElement, string> {
  return new Map(
    [...root.querySelectorAll("select")].map((select) => [
      select,
      JSON.stringify([select.getAttribute("value"), select.innerHTML]),
    ])
  )
}

/** A `value` on `select` is not HTML, so the browser does not read it. */
function showSelections(actual: ParentNode, tree: RenderedTree): void {
  const rendered = tree.fragment.querySelectorAll("select")
  actual.querySelectorAll("select").forEach((select, index) => {
    const after = rendered.item(index)
    if (after !== null) showSelection(select, after, tree)
  })
}

function showInsertedSelections(
  inserted: Element,
  rendered: Element,
  patch: TreePatch
): void {
  const selects = (element: Element) =>
    element.localName === "select"
      ? [element]
      : [...element.querySelectorAll("select")]
  const after = selects(rendered)
  selects(inserted).forEach((select, index) => {
    patch.states.push(() =>
      showSelection(select as HTMLSelectElement, after[index]!, patch.next)
    )
  })
}

type CapturedFocus = Readonly<{
  readonly element: HTMLElement
  readonly selectionStart: number | null
  readonly selectionEnd: number | null
  readonly selectionDirection: "forward" | "backward" | "none" | null
}>

function captureFocus(
  root: Element,
  document: Document
): CapturedFocus | undefined {
  const active = document.activeElement as HTMLElement | null
  if (active === null || active === root || !root.contains(active)) {
    return undefined
  }
  const control = isTextControl(active) ? active : undefined
  return Object.freeze({
    element: active,
    selectionStart: control?.selectionStart ?? null,
    selectionEnd: control?.selectionEnd ?? null,
    selectionDirection: control?.selectionDirection ?? null,
  })
}

function isTextControl(
  element: Element
): element is HTMLInputElement | HTMLTextAreaElement {
  return element.tagName === "INPUT" || element.tagName === "TEXTAREA"
}

/** An element that was moved, or an input made again under the same `id`. */
function restoreFocus(root: Element, focus: CapturedFocus | undefined): void {
  if (focus === undefined) return
  const { element } = focus
  if (root.ownerDocument.activeElement === element) return
  const target = root.contains(element)
    ? element
    : isTextControl(element) && element.id !== ""
      ? [...root.querySelectorAll<HTMLElement>("input, textarea")].find(
          ({ id, tagName }) => id === element.id && tagName === element.tagName
        )
      : undefined
  if (target === undefined) return
  target.focus({ preventScroll: true })
  if (focus.selectionStart === null || focus.selectionEnd === null) return
  try {
    ;(target as HTMLInputElement | HTMLTextAreaElement).setSelectionRange(
      focus.selectionStart,
      focus.selectionEnd,
      focus.selectionDirection ?? undefined
    )
  } catch {
    // Checked controls do not expose a text selection.
  }
}

/**
 * Whether an input method handles the key. Safari sends the Enter that ends a
 * composition after `compositionend`, and only its key code, 229, tells.
 */
function nativeKeyIsComposing(event: Event): boolean {
  return (
    nativeInputIsComposing(event) ||
    (event as Event & { readonly keyCode?: unknown }).keyCode === 229
  )
}

function nativeInputIsComposing(event: Event): boolean {
  return (
    (event as Event & { readonly isComposing?: unknown }).isComposing === true
  )
}
