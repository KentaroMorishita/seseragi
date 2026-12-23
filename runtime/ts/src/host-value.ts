/**
 * The values of the public TypeScript interface (spec 7.12, 7.14): what a
 * host passes to a Seseragi function and what it gets back.
 */
export type HostValueShape =
  | Readonly<{
      kind:
        | "unit"
        | "never"
        | "bool"
        | "int"
        | "float"
        | "string"
        | "char"
        | "bigint"
        | "parameter"
    }>
  | Readonly<{ kind: "array" | "list"; element: HostValueShape }>
  | Readonly<{ kind: "tuple"; elements: ReadonlyArray<HostValueShape> }>
  | Readonly<{ kind: "record"; fields: ReadonlyArray<HostValueField> }>
  | Readonly<{
      kind: "adt"
      variants: Readonly<Record<string, HostValueShape | null>>
    }>
  /** `erased`: the program holds the payload alone, without the tag. */
  | Readonly<{
      kind: "newtype"
      tag: string
      payload: HostValueShape
      erased: boolean
    }>
  /** A branded struct. The host gets its fields but cannot make one. */
  | Readonly<{
      kind: "struct"
      type: string
      fields: ReadonlyArray<HostValueField>
    }>
  /** A branded type that shows nothing of its value. */
  | Readonly<{ kind: "opaque"; type: string }>
  /** Delays a shape that refers to itself. */
  | Readonly<{ kind: "lazy"; shape: () => HostValueShape }>

export type HostValueField = Readonly<{
  name: string
  optional?: boolean
  shape: HostValueShape
}>

/** A value that does not have the declared type. It never holds the value. */
export class HostValueError extends TypeError {
  readonly path: string
  readonly expected: string

  constructor(path: string, expected: string) {
    super(`${path} must be ${expected}`)
    this.name = "HostValueError"
    this.path = path
    this.expected = expected
  }
}

type Direction = "input" | "output"

/** The program's values behind the branded values a host holds. */
const branded = new WeakMap<
  object,
  Readonly<{ type: string; value: unknown }>
>()

/** Checks and copies a value the host passes to the program. */
export function hostInput(
  shape: HostValueShape,
  value: unknown,
  path: string
): unknown {
  return convert(shape, value, path, "input")
}

/** Copies a value of the program into the form the host sees. */
export function hostOutput(
  shape: HostValueShape,
  value: unknown,
  path: string
): unknown {
  return convert(shape, value, path, "output")
}

function convert(
  shape: HostValueShape,
  value: unknown,
  path: string,
  direction: Direction
): unknown {
  switch (shape.kind) {
    case "parameter":
      return value
    case "unit":
      if (value !== undefined) invalid(path, "undefined")
      return undefined
    case "never":
      return invalid(path, "absent")
    case "bool":
      if (typeof value !== "boolean") invalid(path, "a boolean")
      return value
    case "int":
      if (typeof value !== "number" || !Number.isSafeInteger(value)) {
        invalid(path, "a safe integer")
      }
      return value === 0 ? 0 : value
    case "float":
      if (typeof value !== "number" || !Number.isFinite(value)) {
        invalid(path, "a finite number")
      }
      return value
    case "string":
      if (typeof value !== "string" || !isScalarText(value)) {
        invalid(path, "a string without lone surrogates")
      }
      return value
    case "char":
      if (
        typeof value !== "string" ||
        [...value].length !== 1 ||
        !isScalarText(value)
      ) {
        invalid(path, "one Unicode scalar")
      }
      return value
    case "bigint":
      if (typeof value !== "bigint") invalid(path, "a bigint")
      return value
    case "array":
      return Object.freeze(
        items(value, path).map((item, index) =>
          convert(shape.element, item, `${path}[${index}]`, direction)
        )
      )
    case "tuple": {
      const values = items(value, path)
      if (values.length !== shape.elements.length) {
        invalid(path, `a tuple of length ${shape.elements.length}`)
      }
      return Object.freeze(
        shape.elements.map((element, index) =>
          convert(element, values[index], `${path}[${index}]`, direction)
        )
      )
    }
    case "list":
      return list(shape.element, value, path, direction)
    case "record":
      return fields(shape.fields, value, path, direction)
    case "adt": {
      const source = object(value, path)
      const { tag } = source
      if (typeof tag !== "string" || !Object.hasOwn(shape.variants, tag)) {
        return invalid(
          `${path}.tag`,
          Object.keys(shape.variants)
            .map((name) => JSON.stringify(name))
            .join(" or ")
        )
      }
      const payload = shape.variants[tag]
      return Object.freeze(
        payload === null || payload === undefined
          ? { tag }
          : {
              tag,
              value: convert(payload, source.value, `${path}.value`, direction),
            }
      )
    }
    case "newtype": {
      const inner = shape.erased && direction === "output"
      const source = inner ? undefined : object(value, path)
      if (source !== undefined && source.tag !== shape.tag) {
        invalid(`${path}.tag`, JSON.stringify(shape.tag))
      }
      const payload = convert(
        shape.payload,
        source === undefined ? value : source.value,
        `${path}.value`,
        direction
      )
      return shape.erased && direction === "input"
        ? payload
        : Object.freeze({ tag: shape.tag, value: payload })
    }
    case "struct":
      return direction === "input"
        ? unbrand(shape.type, value, path)
        : brand(shape.type, value, fields(shape.fields, value, path, direction))
    case "opaque":
      return direction === "input"
        ? unbrand(shape.type, value, path)
        : brand(shape.type, value, Object.freeze({}))
    case "lazy":
      return convert(shape.shape(), value, path, direction)
  }
}

function brand(type: string, value: unknown, host: object): object {
  branded.set(host, { type, value })
  return host
}

function unbrand(type: string, value: unknown, path: string): unknown {
  const held =
    typeof value === "object" && value !== null ? branded.get(value) : undefined
  if (held === undefined || held.type !== type) {
    return invalid(path, `a ${type} that the program returned`)
  }
  return held.value
}

/** Without recursion, so that the length of a list has no limit. */
function list(
  element: HostValueShape,
  value: unknown,
  path: string,
  direction: Direction
): unknown {
  const heads: Array<unknown> = []
  const seen = new Set<object>()
  let cursor = object(value, path)
  while (cursor.tag === "Cons") {
    if (seen.has(cursor)) invalid(path, "a list that ends")
    seen.add(cursor)
    heads.push(
      convert(element, cursor.head, `${path}[${heads.length}]`, direction)
    )
    cursor = object(cursor.tail, `${path} after ${heads.length} items`)
  }
  if (cursor.tag !== "Empty") {
    invalid(`${path} after ${heads.length} items`, '"Empty" or "Cons"')
  }
  let result: object = Object.freeze({ tag: "Empty" })
  for (const head of heads.reverse()) {
    result = Object.freeze({ tag: "Cons", head, tail: result })
  }
  return result
}

function fields(
  shapes: ReadonlyArray<HostValueField>,
  value: unknown,
  path: string,
  direction: Direction
): object {
  const source = object(value, path)
  const copy: Record<string, unknown> = {}
  for (const field of shapes) {
    const at = `${path}.${field.name}`
    if (!Object.hasOwn(source, field.name)) {
      if (field.optional) continue
      invalid(at, "present")
    }
    // Not an assignment, which `__proto__` would turn into something else.
    Object.defineProperty(copy, field.name, {
      enumerable: true,
      value: convert(field.shape, source[field.name], at, direction),
    })
  }
  return Object.freeze(copy)
}

function items(value: unknown, path: string): ReadonlyArray<unknown> {
  if (!Array.isArray(value)) return invalid(path, "an array")
  // A copy that has `undefined` in place of holes.
  return Array.from(value)
}

function object(value: unknown, path: string): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return invalid(path, "an object")
  }
  return value as Record<string, unknown>
}

function isScalarText(text: string): boolean {
  return !/\p{Surrogate}/u.test(text)
}

function invalid(path: string, expected: string): never {
  throw new HostValueError(path, expected)
}
