import type { SemanticInspection, SemanticOrigin } from "./semantic-inspection"

export const compatibilityClasses = [
  "direct",
  "normalized",
  "opaque-preserved",
  "safe-boundary",
  "policy-required",
  "runtime-abi-unresolved",
  "uninterpreted",
] as const
export type CompatibilityClass = (typeof compatibilityClasses)[number]
export type CompatibilityReason = Readonly<{
  typeRef: number
  classification: CompatibilityClass
  rule: string
  reason: string
  policy: Readonly<{ name: string; version: string }> | null
}>
export type CompatibilitySymbol = Readonly<{
  publicName: string
  typeRef: number
  classification: CompatibilityClass
  semanticClassification: CompatibilityClass
  projectionClassification: CompatibilityClass | null
  runtimeAbiUnresolved: boolean
  types: readonly number[]
  /** Symbols that the types name; each has an entry of its own. */
  references: readonly string[]
  reasons: readonly CompatibilityReason[]
  origins: readonly SemanticOrigin[]
}>
/** A declaration that is not exported, but that an exported one reaches. */
export type PrivateDeclaration = Readonly<{
  publicName: string
  typeRef: number
  types: readonly number[]
  references: readonly string[]
  reasons: readonly CompatibilityReason[]
  origins: readonly SemanticOrigin[]
}>
export type CompatibilityInspection = Readonly<{
  id: string
  graphDigest: string
  counts: readonly Readonly<{
    classification: CompatibilityClass
    count: number
    symbols: readonly string[]
  }>[]
  symbols: Readonly<Record<string, CompatibilitySymbol>>
  privateDeclarations: Readonly<Record<string, PrivateDeclaration>>
}>
function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("Invalid semantic compatibility object")
  return value as Record<string, unknown>
}
function string(value: unknown): string {
  if (typeof value !== "string" || value.trim().length === 0)
    throw new Error("Missing semantic compatibility text")
  return value
}
function classification(value: unknown): CompatibilityClass {
  if (!compatibilityClasses.includes(value as CompatibilityClass))
    throw new Error("Invalid semantic compatibility classification")
  return value as CompatibilityClass
}
function array(value: unknown): unknown[] {
  if (!Array.isArray(value))
    throw new Error("Invalid semantic compatibility list")
  return value
}
function integer(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Invalid semantic compatibility type/count")
  return value
}
export function inspectCompatibilityReport(
  id: string,
  value: unknown,
  semantic: SemanticInspection,
  files: readonly Readonly<{ path: string; source: string }>[]
): CompatibilityInspection {
  const report = object(value)
  if (
    report.schema !== 2 ||
    report.kind !== "seseragi-interop-compatibility-report"
  )
    throw new Error("Unsupported semantic compatibility report")
  const graphDigest = string(report.graphDigest)
  if (!/^[a-f0-9]{64}$/.test(graphDigest) || semantic.id !== id)
    throw new Error("Invalid semantic compatibility identity")
  const nodes = new Map(
    semantic.nodes.map((node) => [Number(node.id), node.node])
  )
  const type = (value: unknown) => {
    const result = integer(value)
    if (!nodes.has(result)) throw new Error("Dangling compatibility type")
    return result
  }
  const origin = (value: unknown): SemanticOrigin => {
    const item = object(value)
    const source = string(item.source)
    const input = files.find((file) => file.path === source)
    if (!input) throw new Error("Missing compatibility source")
    const bytes = new TextEncoder().encode(input.source)
    const start = integer(item.start)
    const end = integer(item.end)
    if (start > end || end > bytes.length)
      throw new Error("Invalid compatibility source range")
    // Reject positions inside UTF-8 scalars, including zero-length ranges.
    const decoder = new TextDecoder("utf-8", { fatal: true })
    decoder.decode(bytes.slice(0, start))
    decoder.decode(bytes.slice(0, end))
    return { source, start, end, rule: string(item.rule) }
  }
  const privateSymbols = new Set(semantic.privateSymbols ?? [])
  const publicSymbols = Object.keys(semantic.symbols).filter(
    (identity) => !privateSymbols.has(identity)
  )
  const reasonOf = (raw: unknown): CompatibilityReason => {
    const reason = object(raw)
    const policy = reason.policy === null ? null : object(reason.policy)
    return {
      typeRef: type(reason.typeRef),
      classification: classification(reason.classification),
      rule: string(reason.rule),
      reason: string(reason.reason),
      policy: policy && {
        name: string(policy.name),
        version: string(policy.version),
      },
    }
  }
  /** The types and references of a symbol, checked against the semantic graph. */
  const contents = (item: Record<string, unknown>) => {
    const types = array(item.types).map(type)
    if (new Set(types).size !== types.length)
      throw new Error("Duplicate compatibility type")
    const references = array(item.references).map(string)
    const named = new Set(types.flatMap((id) => namedSymbols(nodes.get(id))))
    if (
      references.length !== named.size ||
      references.some((name) => !named.has(name))
    )
      throw new Error("Compatibility references differ from the types")
    return { types, references }
  }
  const unsafe = new Set<string>()
  const referrers = new Map<string, string[]>()
  const trace = (
    identity: string,
    { types, references }: ReturnType<typeof contents>
  ) => {
    if (types.some((id) => isUnsafe(nodes.get(id)))) unsafe.add(identity)
    for (const name of references) {
      const known = referrers.get(name)
      if (known) known.push(identity)
      else referrers.set(name, [identity])
    }
  }
  const reportTypes = object(report.types)
  const privateDeclarations: Record<string, PrivateDeclaration> =
    Object.create(null)
  for (const [identity, raw] of Object.entries(
    object(report.privateDeclarations)
  )) {
    const item = object(raw)
    if (!privateSymbols.has(identity))
      throw new Error("Unknown private compatibility declaration")
    const declared = object(semantic.symbols[identity])
    const own = contents(item)
    if (
      item.typeRef !== declared.typeRef ||
      !own.types.includes(Number(item.typeRef))
    )
      throw new Error("Private declaration differs from its semantic root")
    trace(identity, own)
    const statuses = own.types.map((id) => object(reportTypes[id]))
    privateDeclarations[identity] = {
      publicName: string(declared.publicName),
      typeRef: type(item.typeRef),
      ...own,
      reasons: statuses.flatMap((status) =>
        array(status.reasons).map(reasonOf)
      ),
      origins: statuses.flatMap((status) => array(status.origins).map(origin)),
    }
  }
  const symbols: Record<string, CompatibilitySymbol> = Object.create(null)
  for (const [identity, raw] of Object.entries(object(report.symbols))) {
    if (
      !Object.hasOwn(semantic.symbols, identity) ||
      privateSymbols.has(identity)
    )
      throw new Error("Unknown compatibility symbol")
    const item = object(raw)
    const declared = object(semantic.symbols[identity])
    if (
      item.publicName !== declared.publicName ||
      item.typeRef !== declared.typeRef
    )
      throw new Error("Compatibility symbol differs from its semantic root")
    const { types, references } = contents(item)
    trace(identity, { types, references })
    const status = classification(item.classification)
    const semanticStatus = classification(item.semanticClassification)
    const projectionStatus =
      item.projectionClassification === null
        ? null
        : classification(item.projectionClassification)
    if (
      compatibilityClasses.indexOf(status) <
        compatibilityClasses.indexOf(semanticStatus) ||
      (projectionStatus !== null &&
        compatibilityClasses.indexOf(status) <
          compatibilityClasses.indexOf(projectionStatus))
    )
      throw new Error(
        "Compatibility status hides a semantic or projection boundary"
      )
    if (typeof item.runtimeAbiUnresolved !== "boolean")
      throw new Error("Missing compatibility ABI state")
    const reasons = array(item.reasons).map((raw): CompatibilityReason => {
      const reason = reasonOf(raw)
      if (!types.includes(reason.typeRef))
        throw new Error("Compatibility reason belongs to another symbol")
      return reason
    })
    if (!reasons.length) throw new Error("Compatibility symbol has no evidence")
    if (
      status === "safe-boundary" &&
      !reasons.some((reason) => reason.policy !== null)
    )
      throw new Error("Safe compatibility boundary has no applied policy")
    const typeRef = type(item.typeRef)
    if (!types.includes(typeRef))
      throw new Error("Compatibility root is missing")
    symbols[identity] = {
      publicName: string(item.publicName),
      typeRef,
      classification: status,
      semanticClassification: semanticStatus,
      projectionClassification: projectionStatus,
      runtimeAbiUnresolved: item.runtimeAbiUnresolved,
      types,
      references,
      reasons,
      origins: array(item.origins).map(origin),
    }
  }
  // What a symbol reaches through its references is its meaning too.
  const pending = [...unsafe]
  for (let name = pending.pop(); name !== undefined; name = pending.pop()) {
    for (const referrer of referrers.get(name) ?? []) {
      if (unsafe.has(referrer)) continue
      unsafe.add(referrer)
      pending.push(referrer)
    }
  }
  for (const [name, referring] of referrers) {
    if (!symbols[name] && !privateDeclarations[name])
      throw new Error(`Compatibility reference of ${referring[0]} has no entry`)
  }
  for (const name of unsafe) {
    const status = symbols[name]?.classification
    if (status === "direct" || status === "normalized")
      throw new Error("Unsafe meaning cannot count as direct compatibility")
  }
  const counted = new Set<string>()
  const counts = array(report.counts).map((raw, index) => {
    const item = object(raw)
    const status = classification(item.classification)
    if (status !== compatibilityClasses[index])
      throw new Error("Invalid compatibility count order")
    const identities = array(item.symbols).map(string)
    const count = integer(item.count)
    if (count !== identities.length)
      throw new Error("Compatibility count differs from evidence")
    for (const identity of identities) {
      if (counted.has(identity) || symbols[identity]?.classification !== status)
        throw new Error("Compatibility count does not match public symbols")
      counted.add(identity)
    }
    return { classification: status, count, symbols: identities }
  })
  if (
    counts.length !== compatibilityClasses.length ||
    counted.size !== Object.keys(symbols).length ||
    Object.keys(symbols).length !== publicSymbols.length
  )
    throw new Error("Incomplete semantic compatibility counts")
  return { id, graphDigest, counts, symbols, privateDeclarations }
}
function isUnsafe(node: Record<string, unknown> | undefined): boolean {
  return (
    node?.kind === "unresolved" ||
    (node?.kind === "primitive" && node.domain === "dynamic")
  )
}
function namedSymbols(node: Record<string, unknown> | undefined): string[] {
  if (node?.kind === "reference") return [string(node.symbol)]
  if (node?.kind === "namespace")
    return Object.values(object(node.members)).map(string)
  return []
}
