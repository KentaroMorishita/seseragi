import { defectWithSuppressed } from "./cleanup-defect"
import { createEffectExecution, type Effect, run } from "./effect"
import {
  HostValueError,
  type HostValueShape,
  hostInput,
  hostOutput,
} from "./host-value"

/** A public function of a package built as a library (spec 7.12). */
export type LibraryFunction = Readonly<{
  name: string
  parameters: ReadonlyArray<HostValueShape>
  success: HostValueShape
  call: (...input: ReadonlyArray<never>) => unknown
}>

/** `failure` is null for a Task, whose Promise holds the value itself. */
export type LibraryEffect = Readonly<{
  name: string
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
  exported: Pick<LibraryFunction, "name" | "parameters">,
  input: ReadonlyArray<unknown>
): ReadonlyArray<unknown> {
  try {
    return hostInput(
      { kind: "tuple", elements: exported.parameters },
      input,
      "arguments"
    ) as ReadonlyArray<unknown>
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
