import { defectWithSuppressed } from "./cleanup-defect"
import {
  createEffectExecution,
  type Effect,
  type EffectContext,
  type EffectExecution,
  isEffectCancellation,
  run,
  throwIfCancelled,
} from "./effect"
import {
  HostValueError,
  type HostValueShape,
  hostInput,
  hostOutput,
} from "./host-value"
import { providerOperationsSettled } from "./provider"
import {
  type LoadedProviderEntry,
  type ProviderModuleSelection,
  ProviderPackageDefect,
  ProviderPackageLoader,
  type ProviderRuntimeTarget,
} from "./provider-package"

export type HostEmbeddingTarget = Exclude<ProviderRuntimeTarget, "browser">

export type HostInvokeResult<Failure, Success> =
  | Readonly<{ kind: "success"; value: Success }>
  | Readonly<{ kind: "failure"; error: Failure }>
  | Readonly<{ kind: "defect"; defect: unknown }>
  | Readonly<{ kind: "cancelled" }>

/** One exported function. `call` gets the converted arguments in order. */
export type HostExport = Readonly<{
  parameters: ReadonlyArray<HostValueShape>
  failure: HostValueShape
  success: HostValueShape
  call: (
    ...input: ReadonlyArray<never>
  ) => Effect<Record<string, unknown>, unknown, unknown>
}>

export type HostOpenedService = Readonly<{
  service: unknown
  close?: () => void | Promise<void>
}>

/**
 * One field of the environment the exported functions share (spec 15.63).
 * `open` makes its value, from a new instance of `provider` when it has one.
 */
export type HostServiceField = Readonly<{
  field: string
  provider?: ProviderModuleSelection
  /** The host must give `provider` a value that has these methods. */
  binding?: Readonly<{ methods: ReadonlyArray<string> }>
  open: (
    loaded: LoadedProviderEntry | undefined
  ) => HostOpenedService | Promise<HostOpenedService>
}>

/** `bindings` has the field names of `services` as its keys. */
export type HostEmbeddingConfig = Readonly<{
  target: ProviderRuntimeTarget
  services: ReadonlyArray<HostServiceField>
  exports: Readonly<Record<string, HostExport>>
  bindings?: Readonly<Record<string, unknown>>
}>

export type HostInvokeOptions = Readonly<{
  signal?: AbortSignal
}>

export type HostRuntime = Readonly<{
  readonly invoke: <Failure = unknown, Success = unknown>(
    name: string,
    input: unknown,
    options?: HostInvokeOptions
  ) => Promise<HostInvokeResult<Failure, Success>>
  readonly close: () => Promise<void>
}>

export type HostInvokeErrorCode =
  | "closed"
  | "unknown-function"
  | "invalid-input"

/**
 * `invoke` rejects with it before the function runs. A host tells the reasons
 * apart by `code`, also when its bundle holds more than one runtime.
 */
export class HostInvokeError extends Error {
  readonly code: HostInvokeErrorCode

  constructor(code: HostInvokeErrorCode, message: string) {
    super(message)
    this.name = "HostInvokeError"
    this.code = code
  }
}

export async function createHostRuntime(
  config: HostEmbeddingConfig
): Promise<HostRuntime> {
  if (
    config.target !== "node-process" &&
    config.target !== "bun-process" &&
    config.target !== "workers"
  ) {
    throw new TypeError(
      `unsupported host embedding target: ${String(config.target)}`
    )
  }

  const exportMap = new Map<string, HostExport>()
  for (const [name, exported] of Object.entries(config.exports)) {
    if (
      name.length === 0 ||
      typeof exported !== "object" ||
      exported === null ||
      typeof exported.call !== "function"
    ) {
      throw new TypeError(`invalid host export: ${name}`)
    }
    exportMap.set(name, exported)
  }

  const bindings = config.bindings ?? {}
  validateServices(config.services, bindings)

  // The releases of what `create` has made so far, oldest first.
  const releases: Array<Release> = []
  const environment: Record<string, unknown> = Object.create(null)
  try {
    for (const service of config.services) {
      environment[service.field] = await openService(
        service,
        config.target,
        bindings,
        releases
      )
    }
  } catch (error) {
    // The create failure is the one the host gets.
    await releaseAll(releases)
    throw error
  }

  let accepting = true
  let closePromise: Promise<void> | undefined
  const active = new Map<
    symbol,
    Readonly<{ cancel: () => void; settled: Promise<void> }>
  >()

  const invoke = async <Failure = unknown, Success = unknown>(
    name: string,
    input: unknown,
    options?: HostInvokeOptions
  ): Promise<HostInvokeResult<Failure, Success>> => {
    if (!accepting) {
      throw new HostInvokeError("closed", "host runtime is closed")
    }
    const exported = exportMap.get(name)
    if (exported === undefined) {
      throw new HostInvokeError(
        "unknown-function",
        `unknown host export: ${name}`
      )
    }

    const values = checkedInput(exported.parameters, input)

    const id = Symbol("host-invocation")
    const execution = createEffectExecution()
    // `release` waits for the cancellation and reports its failure.
    const cancel = (): void => {
      void execution.cancel().catch(() => undefined)
    }
    if (options?.signal?.aborted) cancel()
    else options?.signal?.addEventListener("abort", cancel, { once: true })

    let markSettled!: () => void
    const settled = new Promise<void>((resolve) => {
      markSettled = resolve
    })
    active.set(id, { cancel, settled })

    const outcome = await runExport<Failure, Success>(
      exported,
      values,
      environment,
      execution.context
    )
    options?.signal?.removeEventListener("abort", cancel)
    try {
      await release(execution)
      return outcome
    } catch (cleanupDefect) {
      return { kind: "defect", defect: withOutcome(cleanupDefect, outcome) }
    } finally {
      active.delete(id)
      markSettled()
    }
  }

  const close = (): Promise<void> => {
    accepting = false
    if (closePromise === undefined) {
      closePromise = (async () => {
        const inflight = [...active.values()]
        for (const entry of inflight) {
          entry.cancel()
        }
        await Promise.allSettled(inflight.map((entry) => entry.settled))
        const [primary, ...notes] = await releaseAll(releases)
        if (primary !== undefined) {
          throw notes.length === 0 ? primary : withNotes(primary, notes)
        }
      })()
    }
    return closePromise
  }

  return Object.freeze({ invoke, close })
}

async function runExport<Failure, Success>(
  exported: HostExport,
  values: ReadonlyArray<unknown>,
  environment: Record<string, unknown>,
  context: EffectContext
): Promise<HostInvokeResult<Failure, Success>> {
  try {
    const result = await run(
      (services: Record<string, unknown>) => {
        try {
          // A pure function does its work in `call`.
          const effect = exported.call(...(values as ReadonlyArray<never>))
          return effect(services, context)
        } catch (error) {
          // A cancellation during the call came before this throw.
          throwIfCancelled(context)
          throw error
        }
      },
      environment,
      context
    )
    // A value that does not have its declared type is a defect: the
    // function already ran (spec 15.26).
    if (result.kind === "success") {
      return {
        kind: "success",
        value: hostOutput(exported.success, result.value, "result") as Success,
      }
    }
    return {
      kind: "failure",
      error: hostOutput(exported.failure, result.error, "error") as Failure,
    }
  } catch (error) {
    // `run` decided which came first (spec 15.27); do not ask again.
    if (isEffectCancellation(error)) return { kind: "cancelled" }
    return { kind: "defect", defect: error }
  }
}

/** Runs the finalizers of an invocation, and its cancellation if any. */
async function release(execution: EffectExecution): Promise<void> {
  if (!execution.context.cancelled) await execution.close()
  // `close` of the runtime can also cancel while the finalizers run.
  if (execution.context.cancelled) await execution.cancel()
}

/** Keeps the outcome that a cleanup defect replaces (spec 15.29). */
function withOutcome(
  cleanupDefect: unknown,
  outcome: HostInvokeResult<unknown, unknown>
): unknown {
  return defectWithSuppressed(
    outcome.kind === "defect"
      ? [outcome.defect, cleanupDefect]
      : [cleanupDefect, outcome]
  )
}

function checkedInput(
  parameters: ReadonlyArray<HostValueShape>,
  input: unknown
): ReadonlyArray<unknown> {
  try {
    return hostInput(
      { kind: "tuple", elements: parameters },
      input,
      "input"
    ) as ReadonlyArray<unknown>
  } catch (error) {
    // Anything else came from the host's object: a getter that throws, or
    // a value nested deeper than the stack.
    throw new HostInvokeError(
      "invalid-input",
      error instanceof HostValueError
        ? error.message
        : "input could not be read"
    )
  }
}

type Release = Readonly<{
  selection: DefectSelection
  run: () => void | Promise<void>
}>

type DefectSelection = Pick<
  ProviderModuleSelection,
  "module" | "provider" | "service" | "source"
>

function validateServices(
  services: ReadonlyArray<HostServiceField>,
  bindings: Readonly<Record<string, unknown>>
): void {
  const byField = new Map<string, HostServiceField>()
  for (const service of services) {
    if (service.field.length === 0) {
      throw new TypeError("host service field must not be empty")
    }
    if (byField.has(service.field)) {
      throw new TypeError(`duplicate host service field: ${service.field}`)
    }
    byField.set(service.field, service)
  }
  for (const field of Object.keys(bindings)) {
    const service = byField.get(field)
    if (service === undefined) {
      throw new TypeError(`unknown host binding: ${field}`)
    }
    if (
      service.binding === undefined ||
      service.provider?.factoryExportName === undefined
    ) {
      throw new TypeError(`host binding is not accepted: ${field}`)
    }
  }
  for (const { field, binding } of services) {
    if (binding === undefined) continue
    if (!Object.hasOwn(bindings, field)) {
      throw new TypeError(`host binding is missing: ${field}`)
    }
    if (!hasMethods(bindings[field], binding.methods)) {
      throw new TypeError(`host binding has the wrong type: ${field}`)
    }
  }
}

/** Looks for the methods without calling them. */
function hasMethods(value: unknown, methods: ReadonlyArray<string>): boolean {
  if (typeof value !== "object" || value === null) return false
  try {
    return methods.every(
      (method) =>
        typeof (value as Record<string, unknown>)[method] === "function"
    )
  } catch {
    return false
  }
}

async function openService(
  service: HostServiceField,
  target: ProviderRuntimeTarget,
  bindings: Readonly<Record<string, unknown>>,
  releases: Array<Release>
): Promise<unknown> {
  const selection: DefectSelection =
    service.provider !== undefined
      ? {
          provider: service.provider.provider,
          service: service.provider.service,
          module: service.provider.module,
          ...(service.provider.source === undefined
            ? {}
            : {
                source: Object.freeze({
                  path: service.provider.source.path,
                  start: service.provider.source.start,
                  end: service.provider.source.end,
                }),
              }),
        }
      : {
          module: "@seseragi/runtime",
          provider: service.field,
          service: service.field,
        }
  let loaded: LoadedProviderEntry | undefined
  if (service.provider !== undefined) {
    // A loader of its own, so that two fields with one provider get two
    // instances (spec 15.63).
    const loader = new ProviderPackageLoader(target, [
      Object.hasOwn(bindings, service.field)
        ? { ...service.provider, bindings: bindings[service.field] }
        : service.provider,
    ])
    releases.push({ selection, run: () => loader.shutdown() })
    loaded = await loader.load(service.provider.provider)
  }
  const opened = await service.open(loaded)
  if (opened.close !== undefined) {
    releases.push({ selection, run: opened.close })
  }
  if (loaded !== undefined) {
    const { entry } = loaded
    releases.push({ selection, run: () => providerOperationsSettled(entry) })
  }
  return opened.service
}

/** Runs every release, newest first, and returns the failures in order. */
async function releaseAll(
  releases: ReadonlyArray<Release>
): Promise<Array<ProviderPackageDefect>> {
  const defects: Array<ProviderPackageDefect> = []
  for (const { selection, run } of [...releases].reverse()) {
    try {
      await run()
    } catch (cause) {
      defects.push(
        cause instanceof ProviderPackageDefect
          ? cause
          : new ProviderPackageDefect(selection, "shutdown", cause)
      )
    }
  }
  return defects
}

function withNotes(
  primary: ProviderPackageDefect,
  notes: ReadonlyArray<ProviderPackageDefect>
): ProviderPackageDefect {
  return new ProviderPackageDefect(primary, "shutdown", primary.cause, [
    ...primary.notes,
    ...notes,
  ])
}
