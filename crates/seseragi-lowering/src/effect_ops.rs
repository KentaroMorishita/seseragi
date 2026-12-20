#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RuntimeEffectOperation {
    pub(crate) core_name: &'static str,
    pub(crate) runtime_feature: &'static str,
    pub(crate) local_name: &'static str,
    pub(crate) module: &'static str,
    pub(crate) export_name: &'static str,
    pub(crate) source_map_name: &'static str,
}

macro_rules! surface_operation {
    ($canonical:literal, $feature:literal, $local:literal, $module:literal, $export:literal) => {
        RuntimeEffectOperation {
            core_name: $canonical,
            runtime_feature: $feature,
            local_name: $local,
            module: $module,
            export_name: $export,
            source_map_name: $export,
        }
    };
}

const RUNTIME_EFFECT_OPERATIONS: &[RuntimeEffectOperation] = &[
    surface_operation!(
        "std/benchmark::ExplicitBenchmarkFailure",
        "benchmark.failure.explicit",
        "_ssrg_benchmark_ExplicitBenchmarkFailure",
        "@seseragi/runtime/benchmark",
        "ExplicitBenchmarkFailure"
    ),
    surface_operation!(
        "std/benchmark::benchmark",
        "benchmark.tree.case",
        "_ssrg_benchmark_benchmark",
        "@seseragi/runtime/benchmark",
        "benchmark"
    ),
    surface_operation!(
        "std/benchmark::suite",
        "benchmark.tree.suite",
        "_ssrg_benchmark_suite",
        "@seseragi/runtime/benchmark",
        "suite"
    ),
    surface_operation!(
        "std/benchmark::inputSize",
        "benchmark.tree.input-size",
        "_ssrg_benchmark_inputSize",
        "@seseragi/runtime/benchmark",
        "inputSize"
    ),
    surface_operation!(
        "std/benchmark::blackBox",
        "benchmark.black-box",
        "_ssrg_benchmark_blackBox",
        "@seseragi/runtime/benchmark",
        "blackBox"
    ),
    surface_operation!(
        "std/benchmark::fail",
        "benchmark.fail",
        "_ssrg_benchmark_fail",
        "@seseragi/runtime/benchmark",
        "fail"
    ),
    surface_operation!(
        "std/test::AssertionFailed",
        "test.failure.assertion",
        "_ssrg_test_AssertionFailed",
        "@seseragi/runtime/test",
        "AssertionFailed"
    ),
    surface_operation!(
        "std/test::ExpectedTypedFailure",
        "test.failure.expected-typed",
        "_ssrg_test_ExpectedTypedFailure",
        "@seseragi/runtime/test",
        "ExpectedTypedFailure"
    ),
    surface_operation!(
        "std/test::TypedFailureDidNotMatch",
        "test.failure.typed-mismatch",
        "_ssrg_test_TypedFailureDidNotMatch",
        "@seseragi/runtime/test",
        "TypedFailureDidNotMatch"
    ),
    surface_operation!(
        "std/test::ExplicitTestFailure",
        "test.failure.explicit",
        "_ssrg_test_ExplicitTestFailure",
        "@seseragi/runtime/test",
        "ExplicitTestFailure"
    ),
    surface_operation!(
        "std/test::test",
        "test.tree.case",
        "_ssrg_test_test",
        "@seseragi/runtime/test",
        "test"
    ),
    surface_operation!(
        "std/test::property",
        "test.tree.property",
        "_ssrg_test_property",
        "@seseragi/runtime/test",
        "property"
    ),
    surface_operation!(
        "std/test::functorLaws",
        "test.tree.functorLaws",
        "_ssrg_test_functorLaws",
        "@seseragi/runtime/test",
        "functorLaws"
    ),
    surface_operation!(
        "std/test::applicativeLaws",
        "test.tree.applicativeLaws",
        "_ssrg_test_applicativeLaws",
        "@seseragi/runtime/test",
        "applicativeLaws"
    ),
    surface_operation!(
        "std/test::monadLaws",
        "test.tree.monadLaws",
        "_ssrg_test_monadLaws",
        "@seseragi/runtime/test",
        "monadLaws"
    ),
    surface_operation!(
        "std/test::semigroupLaws",
        "test.tree.semigroupLaws",
        "_ssrg_test_semigroupLaws",
        "@seseragi/runtime/test",
        "semigroupLaws"
    ),
    surface_operation!(
        "std/test::monoidLaws",
        "test.tree.monoidLaws",
        "_ssrg_test_monoidLaws",
        "@seseragi/runtime/test",
        "monoidLaws"
    ),
    surface_operation!(
        "std/test::suite",
        "test.tree.suite",
        "_ssrg_test_suite",
        "@seseragi/runtime/test",
        "suite"
    ),
    surface_operation!(
        "std/test::skip",
        "test.tree.skip",
        "_ssrg_test_skip",
        "@seseragi/runtime/test",
        "skip"
    ),
    surface_operation!(
        "std/test::timeout",
        "test.tree.timeout",
        "_ssrg_test_timeout",
        "@seseragi/runtime/test",
        "timeout"
    ),
    surface_operation!(
        "std/test::equal",
        "test.assert.equal",
        "_ssrg_test_equal",
        "@seseragi/runtime/test",
        "equal"
    ),
    surface_operation!(
        "std/test::notEqual",
        "test.assert.not-equal",
        "_ssrg_test_notEqual",
        "@seseragi/runtime/test",
        "notEqual"
    ),
    surface_operation!(
        "std/test::isTrue",
        "test.assert.true",
        "_ssrg_test_isTrue",
        "@seseragi/runtime/test",
        "isTrue"
    ),
    surface_operation!(
        "std/test::isFalse",
        "test.assert.false",
        "_ssrg_test_isFalse",
        "@seseragi/runtime/test",
        "isFalse"
    ),
    surface_operation!(
        "std/test::fail",
        "test.assert.fail",
        "_ssrg_test_fail",
        "@seseragi/runtime/test",
        "fail"
    ),
    surface_operation!(
        "std/test::expectFailure",
        "test.assert.expect-failure",
        "_ssrg_test_expectFailure",
        "@seseragi/runtime/test",
        "expectFailure"
    ),
    RuntimeEffectOperation {
        core_name: "stdin.readLine",
        runtime_feature: "effect.stdin.readLine",
        local_name: "_ssrg_stdin_readLine",
        module: "@seseragi/runtime/stdin",
        export_name: "readLine",
        source_map_name: "readLine",
    },
    RuntimeEffectOperation {
        core_name: "console.print",
        runtime_feature: "effect.console.print",
        local_name: "_ssrg_console_print",
        module: "@seseragi/runtime/console",
        export_name: "print",
        source_map_name: "print",
    },
    RuntimeEffectOperation {
        core_name: "console.println",
        runtime_feature: "effect.console.println",
        local_name: "_ssrg_console_println",
        module: "@seseragi/runtime/console",
        export_name: "println",
        source_map_name: "println",
    },
    RuntimeEffectOperation {
        core_name: "effect.succeed",
        runtime_feature: "effect.core.succeed",
        local_name: "_ssrg_effect_succeed",
        module: "@seseragi/runtime/effect",
        export_name: "succeed",
        source_map_name: "succeed",
    },
    RuntimeEffectOperation {
        core_name: "effect.fail",
        runtime_feature: "effect.core.fail",
        local_name: "_ssrg_effect_fail",
        module: "@seseragi/runtime/effect",
        export_name: "fail",
        source_map_name: "fail",
    },
    surface_operation!(
        "effect.die",
        "effect.core.die",
        "_ssrg_effect_die",
        "@seseragi/runtime/effect",
        "die"
    ),
    RuntimeEffectOperation {
        core_name: "effect.mapError",
        runtime_feature: "effect.core.mapError",
        local_name: "_ssrg_effect_mapError",
        module: "@seseragi/runtime/effect",
        export_name: "mapError",
        source_map_name: "mapError",
    },
    RuntimeEffectOperation {
        core_name: "effect.fromEither",
        runtime_feature: "effect.core.fromEither",
        local_name: "_ssrg_effect_fromEither",
        module: "@seseragi/runtime/effect",
        export_name: "fromEither",
        source_map_name: "fromEither",
    },
    RuntimeEffectOperation {
        core_name: "effect.flatMap",
        runtime_feature: "effect.core.flatMap",
        local_name: "_ssrg_effect_flatMap",
        module: "@seseragi/runtime/effect",
        export_name: "flatMap",
        source_map_name: "flatMap",
    },
    surface_operation!(
        "std/effect::succeed",
        "effect.core.succeed",
        "_ssrg_effect_succeed",
        "@seseragi/runtime/effect",
        "succeed"
    ),
    surface_operation!(
        "std/effect::fail",
        "effect.core.fail",
        "_ssrg_effect_fail",
        "@seseragi/runtime/effect",
        "fail"
    ),
    surface_operation!(
        "std/effect::die",
        "effect.core.die",
        "_ssrg_effect_die",
        "@seseragi/runtime/effect",
        "die"
    ),
    surface_operation!(
        "std/effect::defer",
        "effect.core.defer",
        "_ssrg_effect_defer",
        "@seseragi/runtime/effect",
        "defer"
    ),
    surface_operation!(
        "std/effect::mapError",
        "effect.core.mapError",
        "_ssrg_effect_mapError",
        "@seseragi/runtime/effect",
        "mapError"
    ),
    surface_operation!(
        "std/effect::recover",
        "effect.core.recover",
        "_ssrg_effect_recover",
        "@seseragi/runtime/effect",
        "recover"
    ),
    surface_operation!(
        "std/effect::provide",
        "effect.core.provide",
        "_ssrg_effect_provide",
        "@seseragi/runtime/effect",
        "provide"
    ),
    surface_operation!(
        "std/effect::service",
        "effect.core.service",
        "_ssrg_effect_service",
        "@seseragi/runtime/effect",
        "service"
    ),
    surface_operation!(
        "std/effect::provideSome",
        "effect.core.provide-some",
        "_ssrg_effect_provideSome",
        "@seseragi/runtime/effect",
        "provideSome"
    ),
    surface_operation!(
        "std/effect::attempt",
        "effect.core.attempt",
        "_ssrg_effect_attempt",
        "@seseragi/runtime/effect",
        "attempt"
    ),
    surface_operation!(
        "std/effect::fromEither",
        "effect.core.fromEither",
        "_ssrg_effect_fromEither",
        "@seseragi/runtime/effect",
        "fromEither"
    ),
    surface_operation!(
        "std/effect::fromMaybe",
        "effect.core.from-maybe",
        "_ssrg_effect_fromMaybe",
        "@seseragi/runtime/effect",
        "fromMaybe"
    ),
    surface_operation!(
        "std/effect::acquireRelease",
        "effect.resource.acquire-release",
        "_ssrg_effect_acquireRelease",
        "@seseragi/runtime/effect",
        "acquireRelease"
    ),
    surface_operation!(
        "std/effect::bracket",
        "effect.resource.bracket",
        "_ssrg_effect_bracket",
        "@seseragi/runtime/effect",
        "bracket"
    ),
    surface_operation!(
        "std/effect::ensuring",
        "effect.resource.ensuring",
        "_ssrg_effect_ensuring",
        "@seseragi/runtime/effect",
        "ensuring"
    ),
    surface_operation!(
        "std/effect::onCancel",
        "effect.resource.on-cancel",
        "_ssrg_effect_onCancel",
        "@seseragi/runtime/effect",
        "onCancel"
    ),
    surface_operation!(
        "std/effect::EffectSucceeded",
        "effect.resource.exit.succeeded",
        "_ssrg_effect_EffectSucceeded",
        "@seseragi/runtime/effect",
        "EffectSucceeded"
    ),
    surface_operation!(
        "std/effect::EffectFailed",
        "effect.resource.exit.failed",
        "_ssrg_effect_EffectFailed",
        "@seseragi/runtime/effect",
        "EffectFailed"
    ),
    surface_operation!(
        "std/effect::EffectCancelled",
        "effect.resource.exit.cancelled",
        "_ssrg_effect_EffectCancelled",
        "@seseragi/runtime/effect",
        "EffectCancelled"
    ),
    surface_operation!(
        "std/effect::scoped",
        "effect.resource.scoped",
        "_ssrg_effect_scoped",
        "@seseragi/runtime/effect",
        "scoped"
    ),
    surface_operation!(
        "std/effect::ScheduleStop",
        "effect.schedule.stop",
        "_ssrg_effect_ScheduleStop",
        "@seseragi/runtime/effect",
        "ScheduleStop"
    ),
    surface_operation!(
        "std/effect::ScheduleContinue",
        "effect.schedule.continue",
        "_ssrg_effect_ScheduleContinue",
        "@seseragi/runtime/effect",
        "ScheduleContinue"
    ),
    surface_operation!(
        "std/effect::NegativeRecurrences",
        "effect.schedule.negative-recurrences",
        "_ssrg_effect_NegativeRecurrences",
        "@seseragi/runtime/effect",
        "NegativeRecurrences"
    ),
    surface_operation!(
        "std/effect::schedule",
        "effect.schedule.custom",
        "_ssrg_effect_schedule",
        "@seseragi/runtime/effect",
        "schedule"
    ),
    surface_operation!(
        "std/effect::recurs",
        "effect.schedule.recurs",
        "_ssrg_effect_recurs",
        "@seseragi/runtime/effect",
        "recurs"
    ),
    surface_operation!(
        "std/effect::spaced",
        "effect.schedule.spaced",
        "_ssrg_effect_spaced",
        "@seseragi/runtime/effect",
        "spaced"
    ),
    surface_operation!(
        "std/effect::whileInput",
        "effect.schedule.while-input",
        "_ssrg_effect_whileInput",
        "@seseragi/runtime/effect",
        "whileInput"
    ),
    surface_operation!(
        "std/effect::retry",
        "effect.temporal.retry",
        "_ssrg_effect_retry",
        "@seseragi/runtime/effect",
        "retry"
    ),
    surface_operation!(
        "std/effect::repeat",
        "effect.temporal.repeat",
        "_ssrg_effect_repeat",
        "@seseragi/runtime/effect",
        "repeat"
    ),
    surface_operation!(
        "std/effect::timeout",
        "effect.temporal.timeout",
        "_ssrg_effect_timeout",
        "@seseragi/runtime/effect",
        "timeout"
    ),
    surface_operation!(
        "std/effect::timeoutFail",
        "effect.temporal.timeout-fail",
        "_ssrg_effect_timeoutFail",
        "@seseragi/runtime/effect",
        "timeoutFail"
    ),
    surface_operation!(
        "std/effect::FiberSucceeded",
        "effect.fiber.exit.succeeded",
        "_ssrg_effect_FiberSucceeded",
        "@seseragi/runtime/effect",
        "FiberSucceeded"
    ),
    surface_operation!(
        "std/effect::FiberFailed",
        "effect.fiber.exit.failed",
        "_ssrg_effect_FiberFailed",
        "@seseragi/runtime/effect",
        "FiberFailed"
    ),
    surface_operation!(
        "std/effect::FiberCancelled",
        "effect.fiber.exit.cancelled",
        "_ssrg_effect_FiberCancelled",
        "@seseragi/runtime/effect",
        "FiberCancelled"
    ),
    surface_operation!(
        "std/effect::NonPositiveParallelism",
        "effect.parallelism.non-positive",
        "_ssrg_effect_NonPositiveParallelism",
        "@seseragi/runtime/effect",
        "NonPositiveParallelism"
    ),
    surface_operation!(
        "std/effect::fork",
        "effect.fiber.fork",
        "_ssrg_effect_fork",
        "@seseragi/runtime/effect",
        "fork"
    ),
    surface_operation!(
        "std/effect::await",
        "effect.fiber.await",
        "_ssrg_effect_await",
        "@seseragi/runtime/effect",
        "awaitFiber"
    ),
    surface_operation!(
        "std/effect::poll",
        "effect.fiber.poll",
        "_ssrg_effect_poll",
        "@seseragi/runtime/effect",
        "poll"
    ),
    surface_operation!(
        "std/effect::join",
        "effect.fiber.join",
        "_ssrg_effect_join",
        "@seseragi/runtime/effect",
        "join"
    ),
    surface_operation!(
        "std/effect::interrupt",
        "effect.fiber.interrupt",
        "_ssrg_effect_interrupt",
        "@seseragi/runtime/effect",
        "interrupt"
    ),
    surface_operation!(
        "std/effect::yieldNow",
        "effect.scheduler.yield",
        "_ssrg_effect_yieldNow",
        "@seseragi/runtime/effect",
        "yieldNow"
    ),
    surface_operation!(
        "std/effect::race",
        "effect.fiber.race",
        "_ssrg_effect_race",
        "@seseragi/runtime/effect",
        "race"
    ),
    surface_operation!(
        "std/effect::parallel",
        "effect.parallel",
        "_ssrg_effect_parallel",
        "@seseragi/runtime/effect",
        "parallel"
    ),
    surface_operation!(
        "std/effect::parallelism",
        "effect.parallelism.bounded",
        "_ssrg_effect_parallelism",
        "@seseragi/runtime/effect",
        "parallelism"
    ),
    surface_operation!(
        "std/effect::unboundedParallelism",
        "effect.parallelism.unbounded",
        "_ssrg_effect_unboundedParallelism",
        "@seseragi/runtime/effect",
        "unboundedParallelism"
    ),
    surface_operation!(
        "std/effect::Continue",
        "effect.iterable.continue",
        "_ssrg_effect_Continue",
        "@seseragi/runtime/effect",
        "Continue"
    ),
    surface_operation!(
        "std/effect::Break",
        "effect.iterable.break",
        "_ssrg_effect_Break",
        "@seseragi/runtime/effect",
        "Break"
    ),
    surface_operation!(
        "std/effect::forEachUntil",
        "effect.iterable.for-each-until",
        "_ssrg_effect_forEachUntil",
        "@seseragi/runtime/effect",
        "forEachUntil"
    ),
    surface_operation!(
        "std/effect::forEachParallel",
        "effect.parallelism.for-each",
        "_ssrg_effect_forEachParallel",
        "@seseragi/runtime/effect",
        "forEachParallel"
    ),
    surface_operation!(
        "std/effect::traverseParallel",
        "effect.parallelism.traverse",
        "_ssrg_effect_traverseParallel",
        "@seseragi/runtime/effect",
        "traverseParallel"
    ),
    surface_operation!(
        "std/deferred::make",
        "effect.deferred.make",
        "_ssrg_deferred_make",
        "@seseragi/runtime/deferred",
        "make"
    ),
    surface_operation!(
        "std/deferred::await",
        "effect.deferred.await",
        "_ssrg_deferred_await",
        "@seseragi/runtime/deferred",
        "awaitDeferred"
    ),
    surface_operation!(
        "std/deferred::poll",
        "effect.deferred.poll",
        "_ssrg_deferred_poll",
        "@seseragi/runtime/deferred",
        "poll"
    ),
    surface_operation!(
        "std/deferred::complete",
        "effect.deferred.complete",
        "_ssrg_deferred_complete",
        "@seseragi/runtime/deferred",
        "complete"
    ),
    surface_operation!(
        "std/deferred::succeed",
        "effect.deferred.succeed",
        "_ssrg_deferred_succeed",
        "@seseragi/runtime/deferred",
        "succeed"
    ),
    surface_operation!(
        "std/deferred::fail",
        "effect.deferred.fail",
        "_ssrg_deferred_fail",
        "@seseragi/runtime/deferred",
        "fail"
    ),
    surface_operation!(
        "std/queue::NonPositiveCapacity",
        "effect.queue.non-positive-capacity",
        "_ssrg_queue_NonPositiveCapacity",
        "@seseragi/runtime/queue",
        "NonPositiveCapacity"
    ),
    surface_operation!(
        "std/queue::QueueClosed",
        "effect.queue.closed",
        "_ssrg_queue_QueueClosed",
        "@seseragi/runtime/queue",
        "QueueClosed"
    ),
    surface_operation!(
        "std/queue::bounded",
        "effect.queue.bounded",
        "_ssrg_queue_bounded",
        "@seseragi/runtime/queue",
        "bounded"
    ),
    surface_operation!(
        "std/queue::unbounded",
        "effect.queue.unbounded",
        "_ssrg_queue_unbounded",
        "@seseragi/runtime/queue",
        "unbounded"
    ),
    surface_operation!(
        "std/queue::offer",
        "effect.queue.offer",
        "_ssrg_queue_offer",
        "@seseragi/runtime/queue",
        "offer"
    ),
    surface_operation!(
        "std/queue::take",
        "effect.queue.take",
        "_ssrg_queue_take",
        "@seseragi/runtime/queue",
        "take"
    ),
    surface_operation!(
        "std/queue::tryOffer",
        "effect.queue.try-offer",
        "_ssrg_queue_tryOffer",
        "@seseragi/runtime/queue",
        "tryOffer"
    ),
    surface_operation!(
        "std/queue::tryTake",
        "effect.queue.try-take",
        "_ssrg_queue_tryTake",
        "@seseragi/runtime/queue",
        "tryTake"
    ),
    surface_operation!(
        "std/queue::size",
        "effect.queue.size",
        "_ssrg_queue_size",
        "@seseragi/runtime/queue",
        "size"
    ),
    surface_operation!(
        "std/queue::close",
        "effect.queue.close",
        "_ssrg_queue_close",
        "@seseragi/runtime/queue",
        "close"
    ),
    surface_operation!(
        "std/semaphore::NonPositivePermits",
        "effect.semaphore.non-positive-permits",
        "_ssrg_semaphore_NonPositivePermits",
        "@seseragi/runtime/semaphore",
        "NonPositivePermits"
    ),
    surface_operation!(
        "std/semaphore::make",
        "effect.semaphore.make",
        "_ssrg_semaphore_make",
        "@seseragi/runtime/semaphore",
        "make"
    ),
    surface_operation!(
        "std/semaphore::acquire",
        "effect.semaphore.acquire",
        "_ssrg_semaphore_acquire",
        "@seseragi/runtime/semaphore",
        "acquire"
    ),
    surface_operation!(
        "std/semaphore::release",
        "effect.semaphore.release",
        "_ssrg_semaphore_release",
        "@seseragi/runtime/semaphore",
        "release"
    ),
    surface_operation!(
        "std/semaphore::withPermit",
        "effect.semaphore.with-permit",
        "_ssrg_semaphore_withPermit",
        "@seseragi/runtime/semaphore",
        "withPermit"
    ),
    surface_operation!(
        "std/semaphore::available",
        "effect.semaphore.available",
        "_ssrg_semaphore_available",
        "@seseragi/runtime/semaphore",
        "available"
    ),
    surface_operation!(
        "std/ref::make",
        "effect.ref.make",
        "_ssrg_ref_make",
        "@seseragi/runtime/ref",
        "make"
    ),
    surface_operation!(
        "std/ref::get",
        "effect.ref.get",
        "_ssrg_ref_get",
        "@seseragi/runtime/ref",
        "get"
    ),
    surface_operation!(
        "std/ref::set",
        "effect.ref.set",
        "_ssrg_ref_set",
        "@seseragi/runtime/ref",
        "set"
    ),
    surface_operation!(
        "std/ref::update",
        "effect.ref.update",
        "_ssrg_ref_update",
        "@seseragi/runtime/ref",
        "update"
    ),
    surface_operation!(
        "std/ref::modify",
        "effect.ref.modify",
        "_ssrg_ref_modify",
        "@seseragi/runtime/ref",
        "modify"
    ),
    surface_operation!(
        "std/time::NegativeDuration",
        "time.duration.negative",
        "_ssrg_time_NegativeDuration",
        "@seseragi/runtime/clock",
        "NegativeDuration"
    ),
    surface_operation!(
        "std/time::DurationOutsideRange",
        "time.duration.outside-range",
        "_ssrg_time_DurationOutsideRange",
        "@seseragi/runtime/clock",
        "DurationOutsideRange"
    ),
    surface_operation!(
        "std/time::zeroDuration",
        "time.duration.zero",
        "_ssrg_time_zeroDuration",
        "@seseragi/runtime/clock",
        "zeroDuration"
    ),
    surface_operation!(
        "std/time::nanoseconds",
        "time.duration.nanoseconds",
        "_ssrg_time_nanoseconds",
        "@seseragi/runtime/clock",
        "nanoseconds"
    ),
    surface_operation!(
        "std/time::milliseconds",
        "time.duration.milliseconds",
        "_ssrg_time_milliseconds",
        "@seseragi/runtime/clock",
        "milliseconds"
    ),
    surface_operation!(
        "std/time::seconds",
        "time.duration.seconds",
        "_ssrg_time_seconds",
        "@seseragi/runtime/clock",
        "seconds"
    ),
    surface_operation!(
        "std/time::minutes",
        "time.duration.minutes",
        "_ssrg_time_minutes",
        "@seseragi/runtime/clock",
        "minutes"
    ),
    surface_operation!(
        "std/time::hours",
        "time.duration.hours",
        "_ssrg_time_hours",
        "@seseragi/runtime/clock",
        "hours"
    ),
    surface_operation!(
        "std/time::toNanoseconds",
        "time.duration.to-nanoseconds",
        "_ssrg_time_toNanoseconds",
        "@seseragi/runtime/clock",
        "toNanoseconds"
    ),
    surface_operation!(
        "std/time::addDuration",
        "time.duration.add",
        "_ssrg_time_addDuration",
        "@seseragi/runtime/clock",
        "addDuration"
    ),
    surface_operation!(
        "std/time::durationBetween",
        "time.duration.between",
        "_ssrg_time_durationBetween",
        "@seseragi/runtime/clock",
        "durationBetween"
    ),
    surface_operation!(
        "std/time::InvalidDate",
        "time.invalid-date",
        "_ssrg_time_InvalidDate",
        "@seseragi/runtime/time",
        "InvalidDate"
    ),
    surface_operation!(
        "std/time::InvalidTime",
        "time.invalid-time",
        "_ssrg_time_InvalidTime",
        "@seseragi/runtime/time",
        "InvalidTime"
    ),
    surface_operation!(
        "std/time::InvalidUtcOffsetSeconds",
        "time.invalid-offset",
        "_ssrg_time_InvalidUtcOffsetSeconds",
        "@seseragi/runtime/time",
        "InvalidUtcOffsetSeconds"
    ),
    surface_operation!(
        "std/time::InvalidDateTimeText",
        "time.invalid-text",
        "_ssrg_time_InvalidDateTimeText",
        "@seseragi/runtime/time",
        "InvalidDateTimeText"
    ),
    surface_operation!(
        "std/time::UnknownTimeZone",
        "time.unknown-zone",
        "_ssrg_time_UnknownTimeZone",
        "@seseragi/runtime/time",
        "UnknownTimeZone"
    ),
    surface_operation!(
        "std/time::TimeZoneDatabaseUnavailable",
        "time.database-unavailable",
        "_ssrg_time_TimeZoneDatabaseUnavailable",
        "@seseragi/runtime/time",
        "TimeZoneDatabaseUnavailable"
    ),
    surface_operation!(
        "std/time::TimeZoneDatabaseVersionMismatch",
        "time.database-version-mismatch",
        "_ssrg_time_TimeZoneDatabaseVersionMismatch",
        "@seseragi/runtime/time",
        "TimeZoneDatabaseVersionMismatch"
    ),
    surface_operation!(
        "std/time::Unique",
        "time.resolution.unique",
        "_ssrg_time_Unique",
        "@seseragi/runtime/time",
        "Unique"
    ),
    surface_operation!(
        "std/time::Ambiguous",
        "time.resolution.ambiguous",
        "_ssrg_time_Ambiguous",
        "@seseragi/runtime/time",
        "Ambiguous"
    ),
    surface_operation!(
        "std/time::Gap",
        "time.resolution.gap",
        "_ssrg_time_Gap",
        "@seseragi/runtime/time",
        "Gap"
    ),
    surface_operation!(
        "std/time::localDate",
        "time.local-date",
        "_ssrg_time_localDate",
        "@seseragi/runtime/time",
        "localDate"
    ),
    surface_operation!(
        "std/time::localTime",
        "time.local-time",
        "_ssrg_time_localTime",
        "@seseragi/runtime/time",
        "localTime"
    ),
    surface_operation!(
        "std/time::localDateTime",
        "time.local-date-time",
        "_ssrg_time_localDateTime",
        "@seseragi/runtime/time",
        "localDateTime"
    ),
    surface_operation!(
        "std/time::utcOffset",
        "time.utc-offset",
        "_ssrg_time_utcOffset",
        "@seseragi/runtime/time",
        "utcOffset"
    ),
    surface_operation!(
        "std/time::parseLocalDate",
        "time.parse-local-date",
        "_ssrg_time_parseLocalDate",
        "@seseragi/runtime/time",
        "parseLocalDate"
    ),
    surface_operation!(
        "std/time::parseLocalTime",
        "time.parse-local-time",
        "_ssrg_time_parseLocalTime",
        "@seseragi/runtime/time",
        "parseLocalTime"
    ),
    surface_operation!(
        "std/time::parseLocalDateTime",
        "time.parse-local-date-time",
        "_ssrg_time_parseLocalDateTime",
        "@seseragi/runtime/time",
        "parseLocalDateTime"
    ),
    surface_operation!(
        "std/time::parseOffsetDateTime",
        "time.parse-offset-date-time",
        "_ssrg_time_parseOffsetDateTime",
        "@seseragi/runtime/time",
        "parseOffsetDateTime"
    ),
    surface_operation!(
        "std/time::formatLocalDate",
        "time.format-local-date",
        "_ssrg_time_formatLocalDate",
        "@seseragi/runtime/time",
        "formatLocalDate"
    ),
    surface_operation!(
        "std/time::formatLocalTime",
        "time.format-local-time",
        "_ssrg_time_formatLocalTime",
        "@seseragi/runtime/time",
        "formatLocalTime"
    ),
    surface_operation!(
        "std/time::formatLocalDateTime",
        "time.format-local-date-time",
        "_ssrg_time_formatLocalDateTime",
        "@seseragi/runtime/time",
        "formatLocalDateTime"
    ),
    surface_operation!(
        "std/time::formatOffsetDateTime",
        "time.format-offset-date-time",
        "_ssrg_time_formatOffsetDateTime",
        "@seseragi/runtime/time",
        "formatOffsetDateTime"
    ),
    surface_operation!(
        "std/time::atOffset",
        "time.at-offset",
        "_ssrg_time_atOffset",
        "@seseragi/runtime/time",
        "atOffset"
    ),
    surface_operation!(
        "std/time::offsetInstant",
        "time.offset-instant",
        "_ssrg_time_offsetInstant",
        "@seseragi/runtime/time",
        "offsetInstant"
    ),
    surface_operation!(
        "std/time::offsetLocalDateTime",
        "time.offset-local-date-time",
        "_ssrg_time_offsetLocalDateTime",
        "@seseragi/runtime/time",
        "offsetLocalDateTime"
    ),
    surface_operation!(
        "std/time::timeZoneId",
        "time.zone-id",
        "_ssrg_time_timeZoneId",
        "@seseragi/runtime/time",
        "timeZoneId"
    ),
    surface_operation!(
        "std/time::timeZoneVersion",
        "time.zone-version",
        "_ssrg_time_timeZoneVersion",
        "@seseragi/runtime/time",
        "timeZoneVersion"
    ),
    surface_operation!(
        "std/time::atTimeZone",
        "time.at-zone",
        "_ssrg_time_atTimeZone",
        "@seseragi/runtime/time",
        "atTimeZone"
    ),
    surface_operation!(
        "std/time::resolveLocal",
        "time.resolve-local",
        "_ssrg_time_resolveLocal",
        "@seseragi/runtime/time",
        "resolveLocal"
    ),
    surface_operation!(
        "std/time::zonedInstant",
        "time.zoned-instant",
        "_ssrg_time_zonedInstant",
        "@seseragi/runtime/time",
        "zonedInstant"
    ),
    surface_operation!(
        "std/time::zonedLocalDateTime",
        "time.zoned-local-date-time",
        "_ssrg_time_zonedLocalDateTime",
        "@seseragi/runtime/time",
        "zonedLocalDateTime"
    ),
    surface_operation!(
        "std/time::zonedOffset",
        "time.zoned-offset",
        "_ssrg_time_zonedOffset",
        "@seseragi/runtime/time",
        "zonedOffset"
    ),
    surface_operation!(
        "std/time::zonedTimeZone",
        "time.zoned-zone",
        "_ssrg_time_zonedTimeZone",
        "@seseragi/runtime/time",
        "zonedTimeZone"
    ),
];

pub(crate) fn runtime_effect_operation(core_name: &str) -> Option<RuntimeEffectOperation> {
    // Prelude references retain the canonical callable owner; direct Effect
    // syntax already lowers to the same runtime operation.
    let core_name = match core_name {
        "std/prelude::readLine" => "stdin.readLine",
        "std/prelude::print" => "console.print",
        "std/prelude::println" => "console.println",
        other => other,
    };
    RUNTIME_EFFECT_OPERATIONS
        .iter()
        .copied()
        .find(|operation| operation.core_name == core_name)
}

pub(crate) fn runtime_effect_operation_for_feature(
    feature: &str,
) -> Option<RuntimeEffectOperation> {
    RUNTIME_EFFECT_OPERATIONS
        .iter()
        .copied()
        .find(|operation| operation.runtime_feature == feature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_console_println_runtime_abi() {
        let operation = runtime_effect_operation("console.println").unwrap();

        assert_eq!(operation.runtime_feature, "effect.console.println");
        assert_eq!(operation.module, "@seseragi/runtime/console");
        assert_eq!(operation.export_name, "println");
    }

    #[test]
    fn canonical_prelude_provider_references_share_the_runtime_abi() {
        for (canonical, operation) in [
            ("std/prelude::readLine", "stdin.readLine"),
            ("std/prelude::print", "console.print"),
            ("std/prelude::println", "console.println"),
        ] {
            let reference = runtime_effect_operation(canonical).unwrap();
            let direct = runtime_effect_operation(operation).unwrap();
            assert_eq!(reference.local_name, direct.local_name);
            assert_eq!(reference.runtime_feature, direct.runtime_feature);
        }
        assert!(runtime_effect_operation("fixture/console::println").is_none());
        assert!(runtime_effect_operation("fixture/stdin::readLine").is_none());
    }

    #[test]
    fn rejects_unknown_core_effect_operation() {
        assert!(runtime_effect_operation("stdin.readChunk").is_none());
    }

    #[test]
    fn resolves_console_print_runtime_abi() {
        let operation = runtime_effect_operation("console.print").unwrap();

        assert_eq!(operation.runtime_feature, "effect.console.print");
        assert_eq!(operation.export_name, "print");
    }

    #[test]
    fn resolves_cold_stdin_read_line_runtime_abi() {
        let operation = runtime_effect_operation("stdin.readLine").unwrap();

        assert_eq!(operation.runtime_feature, "effect.stdin.readLine");
        assert_eq!(operation.module, "@seseragi/runtime/stdin");
    }

    #[test]
    fn resolves_effect_composition_runtime_abi() {
        let operation = runtime_effect_operation("effect.flatMap").unwrap();

        assert_eq!(operation.runtime_feature, "effect.core.flatMap");
        assert_eq!(operation.export_name, "flatMap");
    }

    #[test]
    fn resolves_typed_failure_runtime_abi() {
        let operation = runtime_effect_operation("effect.fail").unwrap();

        assert_eq!(operation.runtime_feature, "effect.core.fail");
        assert_eq!(operation.export_name, "fail");
    }

    #[test]
    fn resolves_cold_defect_runtime_abi() {
        for name in ["effect.die", "std/effect::die"] {
            let operation = runtime_effect_operation(name).unwrap();
            assert_eq!(operation.runtime_feature, "effect.core.die");
            assert_eq!(operation.module, "@seseragi/runtime/effect");
            assert_eq!(operation.export_name, "die");
        }
    }

    #[test]
    fn resolves_failure_mapping_runtime_abi() {
        let operation = runtime_effect_operation("effect.mapError").unwrap();

        assert_eq!(operation.runtime_feature, "effect.core.mapError");
        assert_eq!(operation.export_name, "mapError");
    }

    #[test]
    fn resolves_either_conversion_runtime_abi() {
        let operation = runtime_effect_operation("effect.fromEither").unwrap();

        assert_eq!(operation.runtime_feature, "effect.core.fromEither");
        assert_eq!(operation.module, "@seseragi/runtime/effect");
        assert_eq!(operation.export_name, "fromEither");
    }

    #[test]
    fn resolves_standard_effect_ref_and_duration_surfaces() {
        for (canonical, module) in [
            ("std/effect::defer", "@seseragi/runtime/effect"),
            ("std/effect::attempt", "@seseragi/runtime/effect"),
            ("std/effect::acquireRelease", "@seseragi/runtime/effect"),
            ("std/effect::scoped", "@seseragi/runtime/effect"),
            ("std/effect::retry", "@seseragi/runtime/effect"),
            ("std/effect::timeout", "@seseragi/runtime/effect"),
            ("std/ref::make", "@seseragi/runtime/ref"),
            ("std/ref::modify", "@seseragi/runtime/ref"),
            ("std/time::zeroDuration", "@seseragi/runtime/clock"),
            ("std/time::addDuration", "@seseragi/runtime/clock"),
            ("std/time::durationBetween", "@seseragi/runtime/clock"),
        ] {
            assert_eq!(
                runtime_effect_operation(canonical)
                    .unwrap_or_else(|| panic!("missing runtime mapping for {canonical}"))
                    .module,
                module
            );
        }
    }
}
