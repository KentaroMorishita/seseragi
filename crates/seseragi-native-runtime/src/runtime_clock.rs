// Exact opaque Duration values. The two private Int limbs are each safe Ints;
// no language Int/Float is substituted for the nominal Duration owner.
fn native_duration(nanoseconds: u64) -> V {
    assert!(nanoseconds <= i64::MAX as u64);
    V::adt(
        "std/time::Duration",
        V::Tuple(Shared::new(vec![
            V::Int((nanoseconds / 1_000_000_000) as i64),
            V::Int((nanoseconds % 1_000_000_000) as i64),
        ])),
    )
}
fn native_duration_nanoseconds(value: &V) -> Result<u64, String> {
    let V::Adt(value) = value else {
        return Err("native Clock: expected canonical Duration".into());
    };
    if value.get().0 != "std/time::Duration" {
        return Err("native Clock: invalid Duration owner".into());
    }
    let V::Tuple(parts) = &value.get().1 else {
        return Err("native Clock: invalid Duration payload".into());
    };
    let [V::Int(seconds), V::Int(nanos)] = parts.get().as_slice() else {
        return Err("native Clock: invalid Duration limbs".into());
    };
    if *seconds < 0 || !(0..1_000_000_000).contains(nanos) {
        return Err("native Clock: invalid Duration range".into());
    }
    (*seconds as u64)
        .checked_mul(1_000_000_000)
        .and_then(|n| n.checked_add(*nanos as u64))
        .filter(|n| *n <= i64::MAX as u64)
        .ok_or_else(|| "native Clock: Duration outside supported range".into())
}
// An external Clock provider's start functions for `now` and `sleep`, which a
// program registers before `main` (spec 15.58). Without one, the built-in
// host runs. Each start function of an external provider belongs to the
// thread that registered it: a program runs on one thread, and two programs
// in one process must not take each other's provider.
thread_local! {
    static NATIVE_EXTERNAL_CLOCK: std::cell::Cell<Option<(NativeExternalStart, NativeExternalStart)>> = const { std::cell::Cell::new(None) };
}

/// Routes `std/clock::now` and `std/clock::sleep` to an external provider.
/// A program calls it once, before `main` runs.
pub fn native_use_external_clock(now: NativeExternalStart, sleep: NativeExternalStart) {
    NATIVE_EXTERNAL_CLOCK.set(Some((now, sleep)));
}

/// The Rust named codec of `std/time::Duration` and `std/time::Instant`
/// (spec 15.57): whole seconds and the nanoseconds within the second.
pub fn native_clock_duration_parts(value: &V) -> Result<(u64, u32), String> {
    let nanoseconds = native_duration_nanoseconds(value)?;
    Ok((
        nanoseconds / 1_000_000_000,
        (nanoseconds % 1_000_000_000) as u32,
    ))
}

/// A Duration from the codec's parts; the total must stay within
/// 2^63 - 1 nanoseconds.
pub fn native_clock_duration_from_parts(seconds: u64, nanoseconds: u32) -> Result<V, String> {
    if nanoseconds >= 1_000_000_000 {
        return Err("native Clock: Duration nanoseconds must be below one second".into());
    }
    seconds
        .checked_mul(1_000_000_000)
        .and_then(|total| total.checked_add(nanoseconds as u64))
        .filter(|total| *total <= i64::MAX as u64)
        .map(native_duration)
        .ok_or_else(|| "native Clock: Duration outside supported range".into())
}

/// An Instant from the codec's parts: time since the runtime's monotonic
/// origin.
pub fn native_clock_instant_from_parts(seconds: u64, nanoseconds: u32) -> Result<V, String> {
    if nanoseconds >= 1_000_000_000 {
        return Err("native Clock: Instant nanoseconds must be below one second".into());
    }
    Ok(native_clock_instant(
        seconds as u128 * 1_000_000_000 + nanoseconds as u128,
    ))
}

pub fn native_clock_operation(name: &str, arguments: Vec<V>) -> V {
    if let Some((now, sleep)) = NATIVE_EXTERNAL_CLOCK.get() {
        match (name, arguments.as_slice()) {
            ("std/clock::now", [V::Unit]) => return native_external_effect(now, vec![]),
            ("std/clock::sleep", [_]) => return native_external_effect(sleep, arguments),
            _ => {}
        }
    }
    match (name, arguments.as_slice()) {
        ("std/time::zeroDuration", [V::Unit]) => native_duration(0),
        (
            "std/time::nanoseconds"
            | "std/time::milliseconds"
            | "std/time::seconds"
            | "std/time::minutes"
            | "std/time::hours",
            [V::Int(value)],
        ) => {
            let value = checked_int_value(*value);
            let scale = match name {
                "std/time::nanoseconds" => 1,
                "std/time::milliseconds" => 1_000_000,
                "std/time::seconds" => 1_000_000_000,
                "std/time::minutes" => 60_000_000_000,
                "std/time::hours" => 3_600_000_000_000,
                _ => unreachable!(),
            };
            if value < 0 {
                native_left(V::adt("std/time::NegativeDuration", V::Int(value)))
            } else if let Some(nanos) = (value as u64)
                .checked_mul(scale)
                .filter(|n| *n <= i64::MAX as u64)
            {
                native_right(native_duration(nanos))
            } else {
                native_left(V::adt("std/time::DurationOutsideRange", V::Unit))
            }
        }
        ("std/time::toNanoseconds", [value]) => {
            checked_int(native_duration_nanoseconds(value).expect("canonical Duration") as i64)
        }
        ("std/time::addDuration", [right, left]) => {
            let sum = native_duration_nanoseconds(left)
                .ok()
                .zip(native_duration_nanoseconds(right).ok())
                .and_then(|(left, right)| left.checked_add(right))
                .filter(|sum| *sum <= i64::MAX as u64);
            match sum {
                Some(sum) => native_right(native_duration(sum)),
                None => native_left(V::adt("std/time::DurationOutsideRange", V::Unit)),
            }
        }
        ("std/time::durationBetween", [earlier, later]) => {
            let difference = native_time_instant(later).subtract(native_time_instant(earlier));
            if difference.negative {
                match difference.to_safe_int() {
                    Some(value) => native_left(V::adt("std/time::NegativeDuration", V::Int(value))),
                    None => native_left(V::adt("std/time::DurationOutsideRange", V::Unit)),
                }
            } else {
                match difference
                    .decimal()
                    .parse::<u64>()
                    .ok()
                    .filter(|nanos| *nanos <= i64::MAX as u64)
                {
                    Some(nanos) => native_right(native_duration(nanos)),
                    None => native_left(V::adt("std/time::DurationOutsideRange", V::Unit)),
                }
            }
        }
        ("std/time::NegativeDuration", [value]) => {
            V::adt("std/time::NegativeDuration", value.clone())
        }
        ("std/time::DurationOutsideRange", []) => V::adt("std/time::DurationOutsideRange", V::Unit),
        ("std/clock::now", [V::Unit]) => V::leaf(vec![], |_, context| {
            if let Some(environment) = &context.test {
                return Ok(native_clock_instant(environment.borrow().instant));
            }
            static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
            let nanos = ORIGIN
                .get_or_init(std::time::Instant::now)
                .elapsed()
                .as_nanos();
            Ok(native_clock_instant(nanos))
        }),
        ("std/clock::sleep", [_]) => V::effect(
            Instruction::Concurrent(ConcurrentOperation::ClockSleep),
            arguments,
        ),
        _ => panic!("Rust ABI: unadmitted native Clock operation"),
    }
}

fn native_clock_instant(nanoseconds: u128) -> V {
    V::adt(
        "std/time::Instant",
        native_big_int_parse(&nanoseconds.to_string()).payload(),
    )
}

thread_local! {
    static NATIVE_TIMERS: Cell<usize> = const { Cell::new(0) };
    static NATIVE_TIMERS_PEAK: Cell<usize> = const { Cell::new(0) };
    static NATIVE_TIMERS_CREATED: Cell<usize> = const { Cell::new(0) };
}
struct NativeTimer {
    deadline: std::time::Instant,
}
impl NativeTimer {
    fn start(value: &V) -> Result<Self, NativeExit> {
        let nanos = native_duration_nanoseconds(value)
            .map_err(|message| NativeExit::defects(vec![message]))?;
        let deadline = std::time::Instant::now()
            .checked_add(std::time::Duration::from_nanos(nanos))
            .ok_or_else(|| {
                NativeExit::defects(vec![
                    "native Clock: host deadline is outside its range".into()
                ])
            })?;
        NATIVE_TIMERS.with(|live| {
            live.set(live.get() + 1);
            NATIVE_TIMERS_PEAK.with(|peak| peak.set(peak.get().max(live.get())));
        });
        NATIVE_TIMERS_CREATED.with(|n| n.set(n.get() + 1));
        Ok(Self { deadline })
    }
}
impl Drop for NativeTimer {
    fn drop(&mut self) {
        NATIVE_TIMERS.with(|live| live.set(live.get() - 1));
    }
}
pub fn run_native_clock_entry(action: impl FnOnce() -> V, tracing: bool) -> i32 {
    run_native_clock_entry_with_show(action, tracing, |value| V::text(&value.render()))
}
pub fn run_native_clock_entry_with_show(
    action: impl FnOnce() -> V,
    tracing: bool,
    show: fn(V) -> V,
) -> i32 {
    assert_eq!(
        NATIVE_TIMERS.with(Cell::get),
        0,
        "previous native timer retained"
    );
    NATIVE_TIMERS_PEAK.with(|n| n.set(0));
    NATIVE_TIMERS_CREATED.with(|n| n.set(0));
    let code = run_native_entry_with_show(action, tracing, show);
    if std::env::var_os("SESERAGI_NATIVE_METRICS").is_some() {
        eprintln!(
            "native clock timers-live={} timers-peak={} timers-created={}",
            NATIVE_TIMERS.with(Cell::get),
            NATIVE_TIMERS_PEAK.with(Cell::get),
            NATIVE_TIMERS_CREATED.with(Cell::get)
        );
    }
    assert_eq!(
        NATIVE_TIMERS.with(Cell::get),
        0,
        "native timers released after cleanup"
    );
    code
}

impl NativeScheduler {
    fn poll_timers(&mut self) {
        // Do not read a host clock for programs with no pending timer.
        if self.sleepers.is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        while let Some(&(deadline, id)) = self.sleepers.first() {
            if deadline > now {
                break;
            }
            self.sleepers.pop_first();
            let task = self.tasks.get_mut(&id).expect("registered native timer");
            drop(task.timer.take());
            task.machine.resume(
                if task.machine.context.cancelled && !task.machine.context.masked {
                    Err(NativeExit::Cancelled)
                } else {
                    Ok(V::Unit)
                },
            );
            self.ready.push_back(id);
        }
    }
    // The sleeper to wake next on a test clock. A case's clock stands still
    // while one of its Fibers can go on or waits for the host.
    fn next_test_sleeper(&self) -> Option<usize> {
        if self.test_sleepers.is_empty() {
            return None;
        }
        let environment = |id: &usize| self.tasks.get(id)?.machine.context.test.as_ref();
        let mut busy = Vec::<&Rc<RefCell<NativeTestEnvironment>>>::new();
        let hosted = self
            .host_waits()
            .filter_map(|task| task.machine.context.test.as_ref());
        for test in self
            .ready
            .iter()
            .chain(&self.yielded)
            .chain(&self.settling)
            .chain(&self.deciding)
            .filter_map(environment)
            .chain(hosted)
        {
            if !busy.iter().any(|known| Rc::ptr_eq(known, test)) {
                busy.push(test);
            }
        }
        self.test_sleepers
            .iter()
            .filter(|id| {
                environment(id).is_some_and(|test| !busy.iter().any(|busy| Rc::ptr_eq(busy, test)))
            })
            .min_by_key(|id| self.tasks[id].test_sleep)
            .copied()
    }
    // Wakes one Fiber only, so the work after its sleep is done before another
    // Fiber with the same deadline wakes.
    fn wake_test_sleeper(&mut self) {
        let Some(id) = self.next_test_sleeper() else {
            return;
        };
        self.test_sleepers.remove(&id);
        let task = self.tasks.get_mut(&id).expect("sleeping native task");
        let (deadline, _) = task.test_sleep.take().expect("sleep on a test clock");
        let environment = task.machine.context.test.as_ref();
        environment.expect("test clock").borrow_mut().instant = deadline;
        task.checkpoint = true;
        task.machine.resume(Ok(V::Unit));
        self.ready.push_back(id);
    }
    // Whether a case sleeps on a clock that a wait for the host holds back.
    fn test_clock_stopped(&self, environment: &Rc<RefCell<NativeTestEnvironment>>) -> bool {
        let owned = |task: &NativeTask| {
            let test = task.machine.context.test.as_ref();
            test.is_some_and(|test| Rc::ptr_eq(test, environment))
        };
        self.test_sleepers.iter().any(|id| owned(&self.tasks[id])) && self.host_waits().any(owned)
    }
    fn next_timer_wait(&self) -> Option<std::time::Duration> {
        self.sleepers
            .first()
            .map(|(deadline, _)| deadline.saturating_duration_since(std::time::Instant::now()))
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn a_wait_for_the_host_holds_back_only_its_own_test_clock() {
        fn run_until(scheduler: &mut NativeScheduler, done: impl Fn(&NativeScheduler) -> bool) {
            for _ in 0..100 {
                if done(scheduler) {
                    return;
                }
                scheduler.tick(0);
            }
            panic!("the scheduler made no progress");
        }
        fn context(environment: &Rc<RefCell<NativeTestEnvironment>>) -> NativeContext {
            NativeContext {
                test: Some(environment.clone()),
                ..NativeContext::default()
            }
        }
        let waiting = Rc::new(RefCell::new(NativeTestEnvironment::default()));
        let other = Rc::new(RefCell::new(NativeTestEnvironment::default()));
        let mut scheduler = NativeScheduler::default();
        // A timer of the host stands in for an operation of the host.
        let hosted = scheduler
            .spawn(NativeContext::default(), sleep(60_000))
            .fiber()
            .task;
        run_until(&mut scheduler, |scheduler| {
            scheduler.tasks[&hosted].timer.is_some()
        });
        let task = scheduler.tasks.get_mut(&hosted).unwrap();
        task.machine.context.test = Some(waiting.clone());

        let held = scheduler.spawn(context(&waiting), sleep(5)).fiber().task;
        let free = scheduler.spawn(context(&other), sleep(7)).fiber().task;
        run_until(&mut scheduler, |scheduler| {
            !scheduler.tasks.contains_key(&free)
        });
        assert_eq!(other.borrow().instant, 7_000_000);
        assert!(scheduler.idle());
        assert!(scheduler.test_clock_stopped(&waiting));
        assert_eq!(waiting.borrow().instant, 0);

        scheduler.cancel(hosted);
        run_until(&mut scheduler, |scheduler| {
            !scheduler.tasks.contains_key(&held)
        });
        assert_eq!(waiting.borrow().instant, 5_000_000);
    }

    #[test]
    fn rust_codec_parts_round_trip_durations_and_instants() {
        for nanos in [0_u64, 1, 999_999_999, 1_000_000_000, i64::MAX as u64] {
            let duration = native_duration(nanos);
            let (seconds, within) = native_clock_duration_parts(&duration).unwrap();
            assert_eq!(seconds * 1_000_000_000 + within as u64, nanos);
            let back = native_clock_duration_from_parts(seconds, within).unwrap();
            assert_eq!(native_duration_nanoseconds(&back).unwrap(), nanos);
        }
        assert!(native_clock_duration_from_parts(0, 1_000_000_000).is_err());
        assert!(native_clock_duration_from_parts(i64::MAX as u64, 0).is_err());
        let instant = native_clock_instant_from_parts(5, 7).unwrap();
        assert_eq!(instant_nanos(instant), 5_000_000_007);
        assert!(native_clock_instant_from_parts(0, 1_000_000_000).is_err());
    }
    #[test]
    fn duration_conversion_keeps_exact_range_and_typed_failures() {
        for value in [0, 1, 9_223_372_036_854] {
            let result = native_clock_operation("std/time::milliseconds", vec![V::Int(value)]);
            assert!(result.tagged("std/prelude::Right"));
            assert_eq!(
                native_duration_nanoseconds(&result.payload()).unwrap(),
                value as u64 * 1_000_000
            );
        }
        let negative = native_clock_operation("std/time::milliseconds", vec![V::Int(-1)]);
        assert!(negative.payload().tagged("std/time::NegativeDuration"));
        let large =
            native_clock_operation("std/time::milliseconds", vec![V::Int(9_223_372_036_855)]);
        assert!(large.payload().tagged("std/time::DurationOutsideRange"));
        assert_eq!(
            native_duration_nanoseconds(&native_duration(i64::MAX as u64)).unwrap(),
            i64::MAX as u64
        );
        assert!(native_duration_nanoseconds(&V::adt("local::Duration", V::Unit)).is_err());
        drop((negative, large));
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn all_duration_units_keep_exact_limbs_and_their_last_valid_input() {
        for (name, scale) in [
            ("nanoseconds", 1),
            ("milliseconds", 1_000_000),
            ("seconds", 1_000_000_000),
            ("minutes", 60_000_000_000),
            ("hours", 3_600_000_000_000),
        ] {
            let operation = format!("std/time::{name}");
            let maximum = (i64::MAX / scale).min(9_007_199_254_740_991);
            for input in [0, 1, maximum] {
                let result = native_clock_operation(&operation, vec![V::Int(input)]);
                assert!(result.tagged("std/prelude::Right"), "{name}: {input}");
                assert_eq!(
                    native_duration_nanoseconds(&result.payload()).unwrap(),
                    (input * scale) as u64,
                    "{name}: {input}"
                );
            }
            for input in [-1, -9_007_199_254_740_991] {
                let result = native_clock_operation(&operation, vec![V::Int(input)]);
                assert!(result.tagged("std/prelude::Left"));
                assert!(result.payload().tagged("std/time::NegativeDuration"));
                assert_eq!(result.payload().payload().render(), input.to_string());
            }
            if scale != 1 {
                for input in [maximum + 1, 9_007_199_254_740_991] {
                    let result = native_clock_operation(&operation, vec![V::Int(input)]);
                    assert!(result.tagged("std/prelude::Left"));
                    assert!(result.payload().tagged("std/time::DurationOutsideRange"));
                }
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn duration_zero_projection_and_addition_preserve_exact_range() {
        let zero = native_clock_operation("std/time::zeroDuration", vec![V::Unit]);
        assert_eq!(native_duration_nanoseconds(&zero).unwrap(), 0);
        for nanos in [0, 1, 999_999_999, 9_007_199_254_740_991] {
            let result =
                native_clock_operation("std/time::toNanoseconds", vec![native_duration(nanos)]);
            assert!(matches!(result, V::Int(value) if value == nanos as i64));
        }
        for (left, right) in [
            (0, 0),
            (999_999_999, 2),
            (i64::MAX as u64, 0),
            (0, i64::MAX as u64),
            (9_223_372_036_000_000_000, 854_775_807),
        ] {
            let left_value = native_duration(left);
            let right_value = native_duration(right);
            let sum = native_clock_operation(
                "std/time::addDuration",
                vec![right_value.clone(), left_value.clone()],
            );
            assert!(sum.tagged("std/prelude::Right"));
            assert_eq!(
                native_duration_nanoseconds(&sum.payload()).unwrap(),
                left + right
            );
            assert_eq!(native_duration_nanoseconds(&left_value).unwrap(), left);
            assert_eq!(native_duration_nanoseconds(&right_value).unwrap(), right);
        }
        for (left, right) in [(i64::MAX as u64, 1), (i64::MAX as u64, i64::MAX as u64)] {
            let result = native_clock_operation(
                "std/time::addDuration",
                vec![native_duration(right), native_duration(left)],
            );
            assert!(result.tagged("std/prelude::Left"));
            assert!(result.payload().tagged("std/time::DurationOutsideRange"));
        }
        let invalid = V::adt("other::Duration", V::Unit);
        let result = native_clock_operation("std/time::addDuration", vec![invalid, zero]);
        assert!(result.payload().tagged("std/time::DurationOutsideRange"));
        drop(result);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    fn signed_instant(nanoseconds: i128) -> V {
        V::adt(
            "std/time::Instant",
            native_big_int_parse(&nanoseconds.to_string()).payload(),
        )
    }

    #[test]
    fn duration_between_measures_ordered_instants_and_reports_reversed_ones() {
        let between = |earlier: i128, later: i128| {
            native_clock_operation(
                "std/time::durationBetween",
                vec![signed_instant(earlier), signed_instant(later)],
            )
        };
        for (earlier, later, expected) in [
            (0, 0, 0),
            (
                1_700_000_000_000_000_000,
                1_700_000_000_250_000_000,
                250_000_000,
            ),
            (-5, 7, 12),
            (-(i64::MAX as i128), 0, i64::MAX as u64),
        ] {
            let result = between(earlier, later);
            assert!(result.tagged("std/prelude::Right"));
            assert_eq!(
                native_duration_nanoseconds(&result.payload()).unwrap(),
                expected
            );
        }
        let reversed = between(1_000, 1);
        assert!(reversed.payload().tagged("std/time::NegativeDuration"));
        assert!(matches!(reversed.payload().payload(), V::Int(-999)));
        for (earlier, later) in [(0, i64::MAX as i128 + 1), (9_007_199_254_740_992, 0)] {
            let result = between(earlier, later);
            assert!(result.tagged("std/prelude::Left"));
            assert!(result.payload().tagged("std/time::DurationOutsideRange"));
        }
        let edge = between(9_007_199_254_740_991, 0);
        assert!(matches!(
            edge.payload().payload(),
            V::Int(-9_007_199_254_740_991)
        ));
    }

    fn instant_nanos(value: V) -> u128 {
        assert!(value.tagged("std/time::Instant"));
        let V::BigInt(nanos) = value.payload() else {
            panic!()
        };
        nanos.get().decimal().parse().unwrap()
    }

    #[test]
    fn now_is_a_cold_replayable_monotonic_effect_with_exact_opaque_instants() {
        for nanos in [0, 1, i64::MAX as u128, u64::MAX as u128, u128::MAX] {
            assert_eq!(instant_nanos(native_clock_instant(nanos)), nanos);
        }
        let plan = native_clock_operation("std/clock::now", vec![V::Unit]);
        let (instruction, captures) = plan.plan();
        assert!(matches!(instruction, Instruction::Native(_)));
        assert!(captures.is_empty());
        let first = instant_nanos(
            NativeContext::default()
                .root(plan.clone())
                .unwrap_or_else(|_| panic!()),
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
        let second = instant_nanos(
            NativeContext::default()
                .root(plan.clone())
                .unwrap_or_else(|_| panic!()),
        );
        assert!(second >= first + 1_000_000);
        let mut cancelled = NativeContext {
            cancelled: true,
            ..NativeContext::default()
        };
        assert!(matches!(
            cancelled.root(plan.clone()),
            Err(NativeExit::Cancelled)
        ));
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        drop(plan);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn sleep_creation_is_cold_and_repeated_execution_releases_timers() {
        let plan = native_clock_operation("std/clock::sleep", vec![native_duration(0)]);
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        for _ in 0..2 {
            assert!(NativeContext::default().root(plan.clone()).is_ok());
            assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        }
        drop(plan);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn a_sleeper_costs_a_turn_nothing_and_a_cancelled_one_is_forgotten() {
        let mut scheduler = NativeScheduler::default();
        let sleepers = [3, 1, 2].map(|minutes| {
            scheduler
                .spawn(NativeContext::default(), sleep(minutes * 60_000))
                .fiber()
                .task
        });
        while scheduler.tick(0).is_some() || !scheduler.ready.is_empty() {}
        assert!(scheduler.hosted.is_empty());
        let order = |scheduler: &NativeScheduler| {
            scheduler
                .sleepers
                .iter()
                .map(|(_, id)| *id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order(&scheduler),
            [sleepers[1], sleepers[2], sleepers[0]],
            "the earliest deadline comes first"
        );
        scheduler.cancel(sleepers[1]);
        assert_eq!(order(&scheduler), [sleepers[2], sleepers[0]]);
        assert!(scheduler.next_timer_wait().unwrap() > std::time::Duration::from_secs(60));
        scheduler.cancel(sleepers[0]);
        scheduler.cancel(sleepers[2]);
        assert!(scheduler.sleepers.is_empty());
        assert!(scheduler.next_timer_wait().is_none());
        while !scheduler.tasks.is_empty() {
            scheduler.tick(0);
        }
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
    }

    fn then(first: V, next: V) -> V {
        V::bind(first, V::fun(vec![next], |c, _| c[0].clone()))
    }
    fn sleep(millis: u64) -> V {
        native_clock_operation(
            "std/clock::sleep",
            vec![native_duration(millis * 1_000_000)],
        )
    }
    fn append(log: &V, text: &str) -> V {
        V::leaf(vec![log.clone(), V::text(text)], |c, _| {
            c[0].write_reference(binary("+", c[0].read_reference(), c[1].clone()));
            Ok(V::Unit)
        })
    }
    fn await_body_timer() -> V {
        // Observe registration, rather than race two wall-clock deadlines.
        V::effect(
            Instruction::Defer,
            vec![V::fun(vec![], |_, _| {
                if NATIVE_TIMERS.with(Cell::get) == 1 {
                    native_operation("effect.succeed", vec![V::Unit])
                } else {
                    then(
                        native_operation("std/effect::yieldNow", vec![V::Unit]),
                        await_body_timer(),
                    )
                }
            })],
        )
    }
    #[test]
    fn sibling_cancellation_removes_registered_body_timer_and_waits_for_release() {
        enable_cycle_collection();
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        NATIVE_TIMERS_CREATED.with(|n| n.set(0));
        let log = V::reference(V::text(""));
        let ready = V::Deferred(Shared::new(NativeDeferred::default()));
        let signal = native_operation("std/deferred::succeed", vec![V::Unit, ready.clone()]);
        let release = V::fun(vec![then(sleep(0), append(&log, "R"))], |c, _| c[0].clone());
        let acquire = native_operation(
            "std/effect::acquireRelease",
            vec![append(&log, "A"), release],
        );
        // Ten days cannot expire within the outer test's bounded lifetime.
        let child = then(acquire, then(signal, sleep(864_000_000)));
        let parent = V::bind(
            native_operation("std/effect::fork", vec![child]),
            V::fun(vec![ready.clone(), log.clone()], |c, child| {
                then(
                    native_operation("std/deferred::await", vec![c[0].clone()]),
                    then(
                        await_body_timer(),
                        then(
                            append(&c[1], "S"),
                            then(
                                native_operation("std/effect::interrupt", vec![child]),
                                append(&c[1], "C"),
                            ),
                        ),
                    ),
                )
            }),
        );
        assert!(NativeContext {
            gc_every: 1,
            ..NativeContext::default()
        }
        .root(parent)
        .is_ok());
        assert_eq!(log.read_reference().render(), "ASRC");
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        assert_eq!(NATIVE_TIMERS_CREATED.with(Cell::get), 2);
        drop((log, ready));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn acquisition_handoff_registers_release_and_masked_timer_keeps_its_waiter() {
        enable_cycle_collection();
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        // Directly cancel an already suspended masked machine, without any
        // host-time race. Its timer must remain registered and resume normally.
        let mut scheduler = NativeScheduler::default();
        let handle = scheduler.spawn(
            NativeContext {
                masked: true,
                ..NativeContext::default()
            },
            sleep(0),
        );
        let id = handle.fiber().task;
        let mut task = scheduler.tasks.remove(&id).unwrap();
        let NativeTurn::Operation(ConcurrentOperation::ClockSleep, captures) = task.machine.turn()
        else {
            panic!("the real machine must suspend on its Clock operation");
        };
        scheduler.operation(id, &mut task, ConcurrentOperation::ClockSleep, captures);
        assert!(task.machine.state.is_none());
        scheduler.restore(id, task);
        scheduler.ready.clear();
        scheduler.cancel(id);
        assert!(scheduler.tasks[&id].machine.context.cancelled);
        assert!(scheduler.tasks[&id].machine.context.masked);
        assert!(scheduler.tasks[&id].timer.is_some());
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 1);
        scheduler.poll_timers();
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        assert_eq!(scheduler.ready.iter().copied().collect::<Vec<_>>(), [id]);
        assert!(matches!(
            scheduler.tasks[&id].machine.state,
            Some(NativeState::Return(Ok(V::Unit)))
        ));
        drop((scheduler, handle));
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        NATIVE_TIMERS_CREATED.with(|n| n.set(0));
        let log = V::reference(V::text(""));
        let request = V::leaf(vec![log.clone()], |c, context| {
            context.cancelled = true;
            c[0].write_reference(V::text("A"));
            Ok(V::Unit)
        });
        // Successful acquisition registers release before observing this request.
        let acquire = request;
        let release = V::fun(vec![then(sleep(0), append(&log, "R"))], |c, _| c[0].clone());
        let plan = native_operation("std/effect::acquireRelease", vec![acquire, release]);
        assert!(matches!(
            NativeContext {
                gc_every: 1,
                ..NativeContext::default()
            }
            .root(plan),
            Err(NativeExit::Cancelled)
        ));
        assert_eq!(log.read_reference().render(), "AR");
        assert_eq!(NATIVE_TIMERS_CREATED.with(Cell::get), 1);
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        drop(log);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn invalid_duration_is_a_cold_defect_and_still_closes_scope() {
        enable_cycle_collection();
        let released = V::reference(V::Bool(false));
        let release = V::fun(vec![released.clone()], |c, _| {
            native_operation("std/ref::set", vec![V::Bool(true), c[0].clone()])
        });
        let acquire = native_operation(
            "std/effect::acquireRelease",
            vec![native_operation("effect.succeed", vec![V::Unit]), release],
        );
        let bad =
            native_clock_operation("std/clock::sleep", vec![V::adt("other::Duration", V::Unit)]);
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        let result =
            NativeContext::default().root(V::bind(acquire, V::fun(vec![bad], |c, _| c[0].clone())));
        assert!(
            matches!(result, Err(NativeExit::Defect(ref errors)) if errors == &["native Clock: invalid Duration owner"])
        );
        assert_eq!(released.read_reference().render(), "True");
        assert_eq!(NATIVE_TIMERS.with(Cell::get), 0);
        drop((result, released));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
