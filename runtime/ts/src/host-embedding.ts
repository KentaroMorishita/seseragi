import {
  createEffectExecution,
  type Effect,
  isEffectCancellation,
  run,
} from "./effect"
import {
  createProviderRuntimeOwner,
  ProviderPackageLoader,
  type ProviderModuleSelection,
  type ProviderRuntimeTarget,
} from "./provider-package"

export type HostEmbeddingTarget = "node-process" | "bun-process"

export type HostInvokeResult<Failure, Success> =
  | Readonly<{ kind: "success"; value: Success }>
  | Readonly<{ kind: "failure"; error: Failure }>
  | Readonly<{ kind: "defect"; defect: unknown }>
  | Readonly<{ kind: "cancelled" }>

export type HostExportHandler = (
  input: unknown
) => Effect<Record<string, unknown>, unknown, unknown>

export type HostEmbeddingConfig = Readonly<{
  target: ProviderRuntimeTarget
  providers: ReadonlyArray<ProviderModuleSelection>
  exports: Readonly<Record<string, HostExportHandler>>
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

export class HostRuntimeClosedError extends Error {
  constructor() {
    super("host runtime is closed")
    this.name = "HostRuntimeClosedError"
  }
}

export async function createHostRuntime(
  config: HostEmbeddingConfig
): Promise<HostRuntime> {
  if (config.target !== "node-process" && config.target !== "bun-process") {
    throw new TypeError(
      `unsupported host embedding target: ${String(config.target)}`
    )
  }

  const exportMap = new Map<string, HostExportHandler>()
  for (const [name, handler] of Object.entries(config.exports)) {
    if (name.length === 0 || typeof handler !== "function") {
      throw new TypeError(`invalid host export: ${name}`)
    }
    exportMap.set(name, handler)
  }

  const providerByName = new Map(
    config.providers.map((selection) => [selection.provider, selection])
  )
  const bindings = config.bindings ?? {}
  for (const key of Object.keys(bindings)) {
    const selection = providerByName.get(key)
    if (selection === undefined) {
      throw new TypeError(`unknown host binding: ${key}`)
    }
    if (selection.factoryExportName === undefined) {
      throw new TypeError(`provider bindings require factoryExportName: ${key}`)
    }
  }

  const owner = createProviderRuntimeOwner()
  const selections = config.providers.map((selection) =>
    Object.prototype.hasOwnProperty.call(bindings, selection.provider)
      ? { ...selection, bindings: bindings[selection.provider] }
      : selection
  )
  const loader = new ProviderPackageLoader(config.target, selections, owner)

  const environment: Record<string, unknown> = Object.create(null)
  try {
    await loader.start()
    for (const selection of selections) {
      const loaded = await loader.load(selection.provider)
      environment[selection.provider] = loaded.entry
    }
  } catch (error) {
    try {
      await loader.shutdown()
    } catch {
      // Preserve the primary create failure.
    }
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
      throw new HostRuntimeClosedError()
    }
    const handler = exportMap.get(name)
    if (handler === undefined) {
      throw new TypeError(`unknown host export: ${name}`)
    }

    const id = Symbol("host-invocation")
    const execution = createEffectExecution()
    const onExternalAbort = (): void => {
      execution.cancel()
    }
    if (options?.signal !== undefined) {
      if (options.signal.aborted) {
        execution.cancel()
      } else {
        options.signal.addEventListener("abort", onExternalAbort, {
          once: true,
        })
      }
    }

    let markSettled!: () => void
    const settled = new Promise<void>((resolve) => {
      markSettled = resolve
    })
    active.set(id, { cancel: () => execution.cancel(), settled })

    try {
      const result = await run(handler(input), environment, execution.context)
      if (result.kind === "success") {
        return { kind: "success", value: result.value as Success }
      }
      return { kind: "failure", error: result.error as Failure }
    } catch (error) {
      if (isEffectCancellation(error) || execution.context.signal.aborted) {
        return { kind: "cancelled" }
      }
      return { kind: "defect", defect: error }
    } finally {
      options?.signal?.removeEventListener("abort", onExternalAbort)
      try {
        await execution.close()
      } finally {
        active.delete(id)
        markSettled()
      }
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
        await loader.shutdown()
      })()
    }
    return closePromise
  }

  return Object.freeze({ invoke, close })
}
