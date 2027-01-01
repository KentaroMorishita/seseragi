import { type Bytes, fromUint8Array } from "./bytes"
import type { Clock } from "./clock"
import {
  createInstant,
  type Duration,
  durationNanoseconds,
} from "./clock-value"
import type { Console } from "./console-service"
import {
  awaitIdle,
  awaitsHost,
  createEffectExecution,
  type Effect,
  type EffectContext,
  fail as effectFail,
  hasInternalTimer,
  isEffectCancellation,
  onYieldEnd,
  run,
  type Unit,
  unit,
} from "./effect"
import type { LogEvent, Logger } from "./logger-service"
import { renderLogEvent } from "./logger-service"
import { onceTogether } from "./once-together"
import type { Random } from "./random"
import { EmptyRandomIntRange, InvalidProbability } from "./random"
import { locatedDefectMessage } from "./runtime-diagnostic"
import { serviceFailure, serviceSuccess } from "./service"
import type { Debug } from "./show"
import { renderDebug } from "./show"
import { Just, type Maybe, Nothing } from "./sum"
import { whitespace } from "./unicode-properties"

type Eq<Value> = (left: Value) => (right: Value) => boolean

export type TestFailure =
  | Readonly<{
      readonly tag: "AssertionFailed"
      readonly value: Readonly<{
        readonly message: string
        readonly expected: Maybe<string>
        readonly actual: Maybe<string>
      }>
    }>
  | Readonly<{ readonly tag: "ExpectedTypedFailure" }>
  | Readonly<{
      readonly tag: "TypedFailureDidNotMatch"
      readonly value: string
    }>
  | Readonly<{ readonly tag: "ExplicitTestFailure"; readonly value: string }>

export const AssertionFailed = (value: {
  readonly message: string
  readonly expected: Maybe<string>
  readonly actual: Maybe<string>
}): TestFailure => Object.freeze({ tag: "AssertionFailed", value })

export const ExpectedTypedFailure: TestFailure = /* @__PURE__ */ Object.freeze({
  tag: "ExpectedTypedFailure",
})

export const TypedFailureDidNotMatch = (value: string): TestFailure =>
  Object.freeze({ tag: "TypedFailureDidNotMatch", value })

export const ExplicitTestFailure = (value: string): TestFailure =>
  Object.freeze({ tag: "ExplicitTestFailure", value })

type TestCase = Readonly<{
  readonly kind: "case"
  readonly name: string
  readonly body: Effect<TestEnvironment, TestFailure, Unit>
}>

type TestSuite = Readonly<{
  readonly kind: "suite"
  readonly name: string
  readonly children: ReadonlyArray<Test>
}>

type TestSkip = Readonly<{
  readonly kind: "skip"
  readonly reason: string
  readonly child: Test
}>

type TestTimeout = Readonly<{
  readonly kind: "timeout"
  readonly duration: Duration
  readonly child: Test
}>

export type Test = TestCase | TestSuite | TestSkip | TestTimeout

export type TestEnvironment = Readonly<{
  readonly clock: Clock
  readonly random: Random
  readonly console: Console
  readonly logger: Logger
}>

export function test(
  name: string,
  body: Effect<TestEnvironment, TestFailure, Unit>
): Test {
  return Object.freeze({ kind: "case", name, body })
}

const propertySeed = new WeakMap<TestEnvironment, number | string>()

export function property<A>(
  name: string,
  trials: number,
  generate: (random: number) => A,
  shrink: (input: A) => ReadonlyArray<A>,
  holds: (input: A) => boolean,
  debug: Debug<A>
): Test {
  return test(name, async (environment, context) => {
    if (!context) throw new Error("missing test context")
    if (trials <= 0)
      return fail("property requires positive trials")(environment, context)
    for (let trial = 0; trial < trials; trial++) {
      let input = generate(await environment.random.nextInt(context))
      if (holds(input)) continue
      for (let step = 0; step < 100; step++) {
        const candidates = shrink(input)
        const index = candidates.findIndex((candidate) => !holds(candidate))
        if (index < 0) break
        input = candidates[index]!
      }
      return fail(
        `seed=${propertySeed.get(environment)} input=${renderDebug(debug, input)}`
      )(environment, context)
    }
    return unit
  })
}

type Law = (unit: Unit) => boolean
function lawCase(name: string, check: Law): Test {
  return test(name, (env, context) => isTrue(check(unit))(env, context))
}

export function functorLaws(
  name: string,
  identity: Law,
  composition: Law
): Test {
  return suite(name, [
    lawCase("identity", identity),
    lawCase("composition", composition),
  ])
}

export function applicativeLaws(
  name: string,
  identity: Law,
  composition: Law,
  homomorphism: Law,
  interchange: Law
): Test {
  return suite(name, [
    lawCase("identity", identity),
    lawCase("composition", composition),
    lawCase("homomorphism", homomorphism),
    lawCase("interchange", interchange),
  ])
}

export function monadLaws(
  name: string,
  leftIdentity: Law,
  rightIdentity: Law,
  associativity: Law
): Test {
  return suite(name, [
    lawCase("leftIdentity", leftIdentity),
    lawCase("rightIdentity", rightIdentity),
    lawCase("associativity", associativity),
  ])
}

export function semigroupLaws(name: string, associativity: Law): Test {
  return suite(name, [lawCase("associativity", associativity)])
}

export function monoidLaws(
  name: string,
  associativity: Law,
  leftIdentity: Law,
  rightIdentity: Law
): Test {
  return suite(name, [
    lawCase("associativity", associativity),
    lawCase("leftIdentity", leftIdentity),
    lawCase("rightIdentity", rightIdentity),
  ])
}

export function suite(name: string, children: ReadonlyArray<Test>): Test {
  return Object.freeze({
    kind: "suite",
    name,
    children: Object.freeze([...children]),
  })
}

export function skip(reason: string, child: Test): Test {
  return Object.freeze({ kind: "skip", reason, child })
}

export function timeout(duration: Duration, child: Test): Test {
  return Object.freeze({ kind: "timeout", duration, child })
}

export function equal<Value>(
  expected: Value,
  actual: Value,
  equality: Eq<Value>,
  debug: Debug<Value>
): Effect<unknown, TestFailure, Unit> {
  return equality(expected)(actual)
    ? () => unit
    : effectFail(
        AssertionFailed({
          message: "values are not equal",
          expected: Just(renderDebug(debug, expected)),
          actual: Just(renderDebug(debug, actual)),
        })
      )
}

export function notEqual<Value>(
  expected: Value,
  actual: Value,
  equality: Eq<Value>,
  debug: Debug<Value>
): Effect<unknown, TestFailure, Unit> {
  return !equality(expected)(actual)
    ? () => unit
    : effectFail(
        AssertionFailed({
          message: "values are equal",
          expected: Nothing,
          actual: Just(renderDebug(debug, actual)),
        })
      )
}

export function isTrue(value: boolean): Effect<unknown, TestFailure, Unit> {
  return value
    ? () => unit
    : effectFail(
        AssertionFailed({
          message: "expected true",
          expected: Just("true"),
          actual: Just("false"),
        })
      )
}

export function isFalse(value: boolean): Effect<unknown, TestFailure, Unit> {
  return !value
    ? () => unit
    : effectFail(
        AssertionFailed({
          message: "expected false",
          expected: Just("false"),
          actual: Just("true"),
        })
      )
}

export function fail(message: string): Effect<unknown, TestFailure, never> {
  return effectFail(ExplicitTestFailure(message))
}

export function expectFailure<Environment, Failure, Success>(
  predicate: (failure: Failure) => boolean,
  source: Effect<Environment, Failure, Success>,
  debug: Debug<Failure>
): Effect<Environment, TestFailure, Unit> {
  return async (environment, context) => {
    const result = await run(source, environment, context)
    if (result.kind === "success") {
      return effectFail(ExpectedTypedFailure)(environment, context)
    }
    if (!predicate(result.error)) {
      return effectFail(
        TypedFailureDidNotMatch(renderDebug(debug, result.error))
      )(environment, context)
    }
    return unit
  }
}

export type TestModule = Readonly<{
  readonly name: string
  readonly tests: Test
}>

export type TestRunOptions = Readonly<{
  readonly filter?: string
  readonly exact?: string
  readonly jobs: number
  readonly timeoutMs: number
  readonly cleanupGraceMs: number
  readonly seed: number | string
}>

type FlatCase = Readonly<{
  readonly name: string
  readonly body: Effect<TestEnvironment, TestFailure, Unit>
  readonly skipReason?: string
  readonly timeoutMs?: number
}>

type CaseResult = Readonly<{
  readonly status: "passed" | "failed" | "skipped"
  readonly name: string
  readonly reason?: string
  readonly detail?: string
  readonly stdout: string
  readonly stderr: string
  readonly leaked?: true
}>

type TestModuleSource =
  | TestModule
  | Readonly<{
      readonly name: string
      readonly load: () => Promise<Test>
    }>

// CSI, control strings (including OSC links), and shorter escapes.
// Stop unterminated strings at a line break so later lines survive.
const terminalControls =
  // biome-ignore lint/suspicious/noControlCharactersInRegex: Match terminal controls.
  /(?:\x1b\[|\x9b)[ -?]*[@-~]?|(?:\x1b[PX\]^_]|[\x90\x98\x9d-\x9f])[^\r\n]*?(?:\x07|\x9c|\x1b\\|(?=[\r\n]|$))|\x1b[ -/]*[0-~]?|\x9c/g

function testReportText(stream: NodeJS.WriteStream, text: string): string {
  return stream.isTTY ? text : text.replace(terminalControls, "")
}

/** The exit code of a run that Ctrl-C or a termination request stopped. */
const INTERRUPTED = 130

export async function runTestModules(
  sources: ReadonlyArray<TestModuleSource>,
  options: TestRunOptions
): Promise<number> {
  let cases: FlatCase[]
  try {
    const modules: TestModule[] = []
    for (const source of sources) {
      modules.push(
        "load" in source
          ? { name: source.name, tests: await source.load() }
          : source
      )
    }
    cases = discover(modules)
  } catch (error) {
    process.stderr.write(
      `seseragi: ${testReportText(process.stderr, locatedDefectMessage(error))}\n`
    )
    return 2
  }
  cases = cases.filter((entry) =>
    options.exact !== undefined
      ? entry.name === options.exact
      : options.filter === undefined || entry.name.includes(options.filter)
  )
  if (cases.length === 0) {
    process.stderr.write("seseragi: test selection matched zero cases\n")
    return 2
  }

  const results = new Array<CaseResult | undefined>(cases.length)
  let next = 0
  let stopped = false
  let interrupt = (): void => {}
  const interruption = new Promise<"interrupted">((resolve) => {
    interrupt = () => {
      if (stopped) process.exit(INTERRUPTED)
      stopped = true
      resolve("interrupted")
    }
  })
  const onInterrupt = onceTogether(interrupt)
  const onTerminate = onceTogether(interrupt)
  process.on("SIGINT", onInterrupt)
  process.on("SIGTERM", onTerminate)
  const workers = Array.from(
    { length: Math.min(options.jobs, cases.length) },
    async () => {
      while (next < cases.length && !stopped) {
        const position = next
        next += 1
        const entry = cases[position]
        if (entry !== undefined) {
          results[position] = await runCase(entry, options, interruption)
        }
      }
    }
  )
  await Promise.all(workers)
  process.off("SIGINT", onInterrupt)
  process.off("SIGTERM", onTerminate)

  let passed = 0
  let failed = 0
  let skipped = 0
  for (const result of results) {
    // An interrupted run does not start the cases that are left.
    if (result === undefined) continue
    const name = testReportText(process.stdout, result.name)
    const errorName = testReportText(process.stderr, result.name)
    if (result.status === "passed") {
      passed += 1
      process.stdout.write(`PASS ${name}\n`)
    } else if (result.status === "skipped") {
      skipped += 1
      process.stdout.write(
        `SKIP ${name} -- ${testReportText(process.stdout, result.reason ?? "skipped")}\n`
      )
    } else {
      failed += 1
      process.stdout.write(`FAIL ${name}\n`)
      if (result.detail !== undefined) {
        process.stderr.write(
          `${errorName}: ${testReportText(process.stderr, result.detail)}\n`
        )
      }
    }
    if (result.stdout.length > 0) {
      process.stderr.write(
        `${errorName} stdout:\n${testReportText(process.stderr, result.stdout)}`
      )
    }
    if (result.stderr.length > 0) {
      process.stderr.write(
        `${errorName} stderr:\n${testReportText(process.stderr, result.stderr)}`
      )
    }
  }
  process.stdout.write(
    `${passed} passed; ${failed} failed; ${skipped} skipped\n`
  )
  const exitCode = stopped ? INTERRUPTED : failed === 0 ? 0 : 1
  if (results.some((result) => result?.leaked === true)) {
    await flushStream(process.stdout)
    await flushStream(process.stderr)
    process.exit(exitCode)
  }
  return exitCode
}

function flushStream(stream: NodeJS.WriteStream): Promise<void> {
  return new Promise((resolve) => {
    if (stream.writableEnded) {
      resolve()
      return
    }
    stream.end(() => resolve())
  })
}

function discover(modules: ReadonlyArray<TestModule>): FlatCase[] {
  const cases: FlatCase[] = []
  for (const module of modules) {
    validateName([], "module", module.name)
    flatten(module.tests, [module.name], {}, cases)
  }
  const names = new Set<string>()
  for (const entry of cases) {
    if (names.has(entry.name))
      throw new Error(`duplicate test name ${entry.name}`)
    names.add(entry.name)
  }
  return cases
}

function flatten(
  tree: Test,
  parents: ReadonlyArray<string>,
  inherited: Readonly<{ skipReason?: string; timeoutMs?: number }>,
  cases: FlatCase[]
): void {
  if (tree.kind === "skip") {
    validateName(parents, "skip reason", tree.reason)
    flatten(
      tree.child,
      parents,
      { ...inherited, skipReason: tree.reason },
      cases
    )
    return
  }
  if (tree.kind === "timeout") {
    const timeoutMs = Number(durationNanoseconds(tree.duration) / 1_000_000n)
    flatten(tree.child, parents, { ...inherited, timeoutMs }, cases)
    return
  }
  validateName(parents, `${tree.kind} name`, tree.name)
  if (tree.kind === "suite") {
    for (const child of tree.children) {
      flatten(child, [...parents, tree.name], inherited, cases)
    }
    return
  }
  cases.push({
    name: [...parents, tree.name].join("::"),
    body: tree.body,
    ...inherited,
  })
}

function hasAsciiControl(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i)
    if (code < 0x20 || code === 0x7f) return true
  }
  return false
}

/** Spec 11.7. `parents` says where in the tree the name is. */
export function validateName(
  parents: ReadonlyArray<string>,
  kind: string,
  value: string
): void {
  if (
    value.length === 0 ||
    value.includes("::") ||
    whitespace(value.charCodeAt(0)) ||
    whitespace(value.charCodeAt(value.length - 1)) ||
    hasAsciiControl(value)
  ) {
    const place = parents.length === 0 ? "" : `${parents.join("::")}: `
    throw new Error(
      `${place}${kind} ${JSON.stringify(value)} is not allowed; it cannot be empty, start or end with a space, or contain "::" or a control character`
    )
  }
}

// Whether a Fiber sleeps on the clock of a test environment.
const testClockSleeping = new WeakMap<TestEnvironment, () => boolean>()
const stoppedClock =
  "; the test clock stands still while a Fiber waits for the host"

async function runCase(
  entry: FlatCase,
  options: TestRunOptions,
  interruption: Promise<"interrupted">
): Promise<CaseResult> {
  if (entry.skipReason !== undefined) {
    return {
      status: "skipped",
      name: entry.name,
      reason: entry.skipReason,
      stdout: "",
      stderr: "",
    }
  }
  const output = { stdout: "", stderr: "" }
  const execution = createEffectExecution()
  const environment = testEnvironment(options.seed, output)
  const timeoutMs = entry.timeoutMs ?? options.timeoutMs
  let stopTimer: () => void
  const timeoutSignal = new Promise<"timeout">((resolve) => {
    stopTimer = scheduleDeadline(timeoutMs, () => {
      // A Fiber can keep running until a yield ends (spec 10.18).
      if (hasInternalTimer()) {
        onYieldEnd(execution.context, () => resolve("timeout"))
        return false
      }
      resolve("timeout")
      return true
    })
  })
  const body = run(entry.body, environment, execution.context)
    .then((result) => ({ kind: "result" as const, result }))
    .catch((error: unknown) => ({ kind: "defect" as const, error }))
  const outcome = await Promise.race([body, timeoutSignal, interruption])
  stopTimer!()

  if (outcome === "interrupted") {
    const teardown = await within(execution.cancel(), options.cleanupGraceMs)
    return {
      status: "failed",
      name: entry.name,
      detail:
        teardown === "leaked"
          ? "resource leak after interruption"
          : "interrupted",
      ...(teardown === "leaked" ? { leaked: true as const } : {}),
      ...output,
    }
  }
  if (outcome === "timeout") {
    const stopped =
      (testClockSleeping.get(environment)?.() ?? false) &&
      awaitsHost(execution.context)
    const teardown = await within(execution.cancel(), options.cleanupGraceMs)
    return {
      status: "failed",
      name: entry.name,
      detail:
        teardown === "leaked"
          ? "resource leak after timeout"
          : `timed out after ${timeoutMs} ms${stopped ? stoppedClock : ""}`,
      ...(teardown === "leaked" ? { leaked: true as const } : {}),
      ...output,
    }
  }
  if (outcome.kind === "defect") {
    const teardown = await within(execution.cancel(), options.cleanupGraceMs)
    // A Defect from a finalizer explains more than a cancelled body.
    const error =
      isEffectCancellation(outcome.error) && typeof teardown === "object"
        ? teardown.defect
        : outcome.error
    return {
      status: "failed",
      name: entry.name,
      detail:
        teardown === "leaked"
          ? "resource leak after defect"
          : isEffectCancellation(error)
            ? "cancelled"
            : `defect: ${locatedDefectMessage(error)}`,
      ...(teardown === "leaked" ? { leaked: true as const } : {}),
      ...output,
    }
  }
  const teardown = await within(execution.close(), options.cleanupGraceMs)
  if (typeof teardown === "object") {
    return {
      status: "failed",
      name: entry.name,
      detail: `defect: ${locatedDefectMessage(teardown.defect)}`,
      ...output,
    }
  }
  if (teardown === "leaked") {
    return {
      status: "failed",
      name: entry.name,
      detail: "resource leak during cleanup",
      leaked: true,
      ...output,
    }
  }
  return outcome.result.kind === "success"
    ? { status: "passed", name: entry.name, ...output }
    : {
        status: "failed",
        name: entry.name,
        detail: renderFailure(outcome.result.error),
        ...output,
      }
}

const mask64 = 0xffff_ffff_ffff_ffffn

// The standard algorithm of spec 10.10, as the default Random provider has it.
function standardDraws(seed: number | string): () => bigint {
  let mixed = BigInt.asUintN(64, BigInt(seed))
  const mix = (): bigint => {
    mixed = (mixed + 0x9e3779b97f4a7c15n) & mask64
    let value = mixed
    value = ((value ^ (value >> 30n)) * 0xbf58476d1ce4e5b9n) & mask64
    value = ((value ^ (value >> 27n)) * 0x94d049bb133111ebn) & mask64
    return value ^ (value >> 31n)
  }
  let [s0, s1, s2, s3] = [mix(), mix(), mix(), mix()]
  const rotate = (value: bigint, shift: bigint): bigint =>
    ((value << shift) | (value >> (64n - shift))) & mask64
  return () => {
    const output = (rotate((s1 * 5n) & mask64, 7n) * 9n) & mask64
    const shifted = (s1 << 17n) & mask64
    s2 ^= s0
    s3 ^= s1
    s1 ^= s2
    s0 ^= s3
    s2 ^= shifted
    s3 = rotate(s3, 45n)
    return output
  }
}

// A benchmark keeps its own algorithm, so that results stay comparable with
// earlier measurements (spec 10.19).
function benchmarkDraws(seed: number | string, nameHash: string): () => bigint {
  let state = (BigInt(seed) ^ (BigInt(nameHash) + 0x9e3779b97f4a7c15n)) & mask64
  return () => {
    state ^= state << 13n
    state ^= state >> 7n
    state ^= state << 17n
    state &= mask64
    return state
  }
}

export function testEnvironment(
  seed: number | string,
  output: { stdout: string; stderr: string },
  benchmarkNameHash?: string
): TestEnvironment {
  let instant = 0n
  // In the order they began, so the first of the earliest deadline is next.
  const sleepers = new Set<{ deadline: bigint; wake: () => void }>()
  let advancing = false
  // Wakes one Fiber at a time, and the next one only when no Fiber can go on.
  const advance = async (context: EffectContext): Promise<void> => {
    if (advancing) return
    advancing = true
    while (sleepers.size > 0) {
      await awaitIdle(context, () => sleepers.size > 0)
      const next = [...sleepers].reduce<
        { deadline: bigint; wake: () => void } | undefined
      >(
        (first, sleeper) =>
          first === undefined || sleeper.deadline < first.deadline
            ? sleeper
            : first,
        undefined
      )
      if (next === undefined) break
      instant = next.deadline
      next.wake()
    }
    advancing = false
  }
  const clock: Clock = Object.freeze({
    async now() {
      return createInstant(instant)
    },
    async sleep(duration, context) {
      if (context.cancelled) return unit
      await new Promise<void>((resolve) => {
        const wake = (): void => {
          sleepers.delete(sleeper)
          detach()
          resolve()
        }
        const sleeper = {
          deadline: instant + durationNanoseconds(duration),
          wake,
        }
        sleepers.add(sleeper)
        const detach = context.onCancel(async () => wake())
        void advance(context)
      })
      return unit
    },
  })
  const benchmark = benchmarkNameHash !== undefined
  const next = benchmark
    ? benchmarkDraws(seed, benchmarkNameHash)
    : standardDraws(seed)
  const below = (width: bigint): bigint => {
    const limit = benchmark ? 1n << 64n : (1n << 64n) - ((1n << 64n) % width)
    let output = next()
    while (output >= limit) output = next()
    return output % width
  }
  const random: Random = Object.freeze({
    async algorithmId() {
      return benchmark ? "seseragi-test-xorshift64" : "seseragi-xoshiro256ss-v1"
    },
    async nextBool() {
      return (next() & 1n) === 1n
    },
    async nextInt() {
      return Number(
        benchmark ? BigInt.asIntN(32, next()) : BigInt.asIntN(53, next() >> 11n)
      )
    },
    async intBetween(lower, upperExclusive) {
      if (upperExclusive <= lower) {
        return serviceFailure(EmptyRandomIntRange({ lower, upperExclusive }))
      }
      const width = BigInt(upperExclusive) - BigInt(lower)
      return serviceSuccess(Number(BigInt(lower) + below(width)))
    },
    async unitFloat() {
      return Number(next() >> 11n) / 9_007_199_254_740_992
    },
    async chance(probability) {
      if (probability < 0 || probability > 1 || !Number.isFinite(probability)) {
        return serviceFailure(InvalidProbability(probability))
      }
      // Benchmarks historically consume a draw even at the endpoints.
      if (!benchmark && (probability === 0 || probability === 1)) {
        return serviceSuccess(probability === 1)
      }
      return serviceSuccess(
        Number(next() >> 11n) / 9_007_199_254_740_992 < probability
      )
    },
    async randomBytes(size) {
      const bytes = new Uint8Array(size)
      const width = benchmark ? 1 : 8
      for (let cursor = 0; cursor < size; cursor += width) {
        let output = next()
        const end = Math.min(cursor + width, size)
        for (let index = cursor; index < end; index += 1) {
          bytes[index] = Number(output & 0xffn)
          output >>= 8n
        }
      }
      return fromUint8Array(bytes) as Bytes
    },
    async chooseIndex(length) {
      return length === 0 ? 0 : Number(below(BigInt(length)))
    },
    async shuffleIndices(length) {
      const values = Array.from({ length }, (_, index_) => index_)
      for (let cursor = length - 1; cursor > 0; cursor -= 1) {
        const other = Number(below(BigInt(cursor + 1)))
        const value = values[cursor]
        values[cursor] = values[other] as number
        values[other] = value as number
      }
      return values
    },
  })
  const console: Console = Object.freeze({
    print(value) {
      output.stdout += value
      return serviceSuccess(unit)
    },
    println(value) {
      output.stdout += `${value}\n`
      return serviceSuccess(unit)
    },
    error(value) {
      output.stderr += value
      return serviceSuccess(unit)
    },
    errorLine(value) {
      output.stderr += `${value}\n`
      return serviceSuccess(unit)
    },
    flush() {
      return serviceSuccess(unit)
    },
  })
  const logger: Logger = Object.freeze({
    log(event: LogEvent) {
      output.stderr += `${renderLogEvent(event)}\n`
      return serviceSuccess(unit)
    },
  })
  const environment = Object.freeze({ clock, random, console, logger })
  propertySeed.set(environment, seed)
  testClockSleeping.set(environment, () => sleepers.size > 0)
  return environment
}

// Hosts can turn longer delays into a 1 ms timer. Recheck elapsed time
// between chunks, and retry on the next turn while internal work drains.
const maxTimerMs = 2_147_483_647

export function scheduleDeadline(
  timeoutMs: number,
  expire: () => boolean
): () => void {
  const deadline = performance.now() + timeoutMs
  const check = (): void => {
    const remaining = Math.ceil(deadline - performance.now())
    if (remaining > 0) {
      timer = setTimeout(check, Math.min(remaining, maxTimerMs))
    } else if (!expire()) {
      timer = setTimeout(check, 0)
    }
  }
  let timer = setTimeout(check, Math.min(timeoutMs, maxTimerMs))
  return () => clearTimeout(timer)
}

/** How closing a case ended: a finalizer can raise a Defect of its own. */
type Teardown = "released" | "leaked" | Readonly<{ defect: unknown }>

async function within(
  source: Promise<void>,
  timeoutMs: number
): Promise<Teardown> {
  let stopTimer: () => void
  const expired = new Promise<"leaked">((resolve) => {
    stopTimer = scheduleDeadline(timeoutMs, () => {
      // Let internal drains finish even with zero grace (spec 10.18).
      if (hasInternalTimer()) return false
      resolve("leaked")
      return true
    })
  })
  const result = await Promise.race([
    source.then(
      () => "released" as const,
      (defect: unknown) => ({ defect })
    ),
    expired,
  ])
  stopTimer!()
  return result
}

function renderFailure(failure: TestFailure): string {
  if (failure.tag === "ExpectedTypedFailure") return "expected a typed failure"
  if (failure.tag === "ExplicitTestFailure") return failure.value
  if (failure.tag === "TypedFailureDidNotMatch") {
    return `typed failure did not match: ${failure.value}`
  }
  const expected =
    failure.value.expected.tag === "Just"
      ? `; expected ${failure.value.expected.value}`
      : ""
  const actual =
    failure.value.actual.tag === "Just"
      ? `; actual ${failure.value.actual.value}`
      : ""
  return `${failure.value.message}${expected}${actual}`
}
