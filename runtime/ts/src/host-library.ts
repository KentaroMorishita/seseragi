import { defectWithSuppressed } from "./cleanup-defect"
import { createEffectExecution, type Effect, run } from "./effect"
import {
  HostValueError,
  type HostValueShape,
  hostInput,
  hostOutput,
} from "./host-value"

/** A trait dictionary that the caller passes as one object (spec 7.14). */
export type LibraryDictionary = Readonly<{
  methods: ReadonlyArray<
    Readonly<{
      /** The trait's name for the method, and the caller's. */
      method: string
      name: string
      parameters: ReadonlyArray<HostValueShape>
      success: HostValueShape
    }>
  >
}>

/**
 * A public function of a package built as a library (spec 7.12). The
 * dictionaries come first in the caller's arguments and last in `call`.
 */
export type LibraryFunction = Readonly<{
  name: string
  dictionaries?: ReadonlyArray<LibraryDictionary>
  parameters: ReadonlyArray<HostValueShape>
  success: HostValueShape
  call: (...input: ReadonlyArray<never>) => unknown
}>

/** `failure` is null for a Task, whose Promise holds the value itself. */
export type LibraryEffect = Readonly<{
  name: string
  dictionaries?: ReadonlyArray<LibraryDictionary>
  parameters: ReadonlyArray<HostValueShape>
  failure: HostValueShape | null
  success: HostValueShape
  call: (
    ...input: ReadonlyArray<never>
  ) => Effect<Record<string, never>, unknown, unknown>
}>

/** Throws a HostValueError for arguments that do not have their types. */
export function libraryFunction(
  exported: LibraryFunction
): (...input: ReadonlyArray<unknown>) => unknown {
  return (...input) => {
    const values = checkedArguments(exported, input)
    return checkedResult(
      exported.name,
      exported.success,
      exported.call(...(values as ReadonlyArray<never>))
    )
  }
}

/**
 * The Promise rejects for wrong arguments, a defect and a cancellation. A
 * typed failure is the `Left` of the Either it resolves to.
 */
export function libraryEffect(
  exported: LibraryEffect
): (...input: ReadonlyArray<unknown>) => Promise<unknown> {
  return async (...input) => {
    const values = checkedArguments(exported, input)
    const execution = createEffectExecution()
    let result: unknown
    try {
      const outcome = await run(
        (environment: Record<string, never>) =>
          exported.call(...(values as ReadonlyArray<never>))(
            environment,
            execution.context
          ),
        {},
        execution.context
      )
      if (outcome.kind === "success") {
        const value = checkedResult(
          exported.name,
          exported.success,
          outcome.value
        )
        result = exported.failure === null ? value : { tag: "Right", value }
      } else {
        if (exported.failure === null) {
          throw new Error(`${exported.name} failed although it cannot fail`)
        }
        result = {
          tag: "Left",
          value: checkedResult(exported.name, exported.failure, outcome.error),
        }
      }
    } catch (error) {
      try {
        await execution.close()
      } catch (cleanup) {
        throw defectWithSuppressed([error, cleanup])
      }
      throw error
    }
    await execution.close()
    return result
  }
}

function checkedArguments(
  exported: Pick<LibraryFunction, "name" | "dictionaries" | "parameters">,
  input: ReadonlyArray<unknown>
): ReadonlyArray<unknown> {
  try {
    const dictionaries = exported.dictionaries ?? []
    const values = hostInput(
      {
        kind: "tuple",
        elements: [
          // Checked below, one method at a time.
          ...dictionaries.map((): HostValueShape => ({ kind: "parameter" })),
          ...exported.parameters,
        ],
      },
      input,
      "arguments"
    ) as ReadonlyArray<unknown>
    return [
      ...values.slice(dictionaries.length),
      ...dictionaries.map((dictionary, index) =>
        checkedDictionary(
          exported.name,
          dictionary,
          values[index],
          `arguments[${index}]`
        )
      ),
    ]
  } catch (error) {
    if (error instanceof HostValueError) throw error
    // Anything else came from the caller's object: a getter that throws, or
    // a value nested deeper than the stack.
    throw new HostValueError("arguments", "readable values")
  }
}

/** The function already ran, so this is a defect and not a HostValueError. */
function checkedResult(
  name: string,
  shape: HostValueShape,
  value: unknown
): unknown {
  try {
    return hostOutput(shape, value, "result")
  } catch {
    throw new Error(`${name} returned a value without its declared type`)
  }
}

/**
 * Reads the methods once, before the function runs, so that a caller that
 * changes the object later does not change the result.
 */
function checkedDictionary(
  name: string,
  dictionary: LibraryDictionary,
  value: unknown,
  path: string
): Readonly<Record<string, unknown>> {
  if (typeof value !== "object" || value === null) {
    throw new HostValueError(path, "an object with the methods of the trait")
  }
  const methods: Record<string, unknown> = Object.create(null)
  for (const method of dictionary.methods) {
    const host = Reflect.get(value, method.name)
    const at = `${path}.${method.name}`
    if (typeof host !== "function") throw new HostValueError(at, "a function")
    const call = (input: ReadonlyArray<unknown>): unknown => {
      const values = input.map((item, index) =>
        checkedResult(name, method.parameters[index] as HostValueShape, item)
      )
      // An exception of the caller's method reaches the caller unchanged.
      const result = Reflect.apply(host, value, values)
      try {
        return hostInput(method.success, result, `${at} result`)
      } catch (error) {
        if (error instanceof HostValueError) throw error
        throw new HostValueError(`${at} result`, "a readable value")
      }
    }
    const collect =
      (input: ReadonlyArray<unknown>) =>
      (item: unknown): unknown => {
        const next = [...input, item]
        return next.length < method.parameters.length
          ? collect(next)
          : call(next)
      }
    methods[method.method] =
      method.parameters.length === 0 ? () => call([]) : collect([])
  }
  return Object.freeze(methods)
}
