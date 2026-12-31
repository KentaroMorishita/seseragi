pub fn native_effect_control(name: &str, dictionaries: Vec<V>, arguments: Vec<V>) -> V {
    match name {
        "std/effect::Continue" | "std/effect::Break" => {
            assert!(dictionaries.is_empty() && arguments.is_empty());
            V::adt(
                if name == "std/effect::Continue" {
                    "std/effect::Continue"
                } else {
                    "std/effect::Break"
                },
                V::Unit,
            )
        }
        "std/effect::attempt" => {
            assert!(dictionaries.is_empty());
            let [_] = arguments.as_slice() else {
                panic!("Rust ABI: attempt source arity")
            };
            V::effect(Instruction::Attempt, arguments)
        }
        "std/effect::fromMaybe" => {
            assert!(dictionaries.is_empty());
            let [error, value]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: fromMaybe source arity"));
            if value.tagged("std/prelude::Nothing") {
                native_operation("effect.fail", vec![error])
            } else {
                assert!(
                    value.tagged("std/prelude::Just"),
                    "Rust ABI: fromMaybe owner"
                );
                native_operation("effect.succeed", vec![value.payload()])
            }
        }
        "std/effect::forEachUntil" => {
            let [dictionary]: [V; 1] = dictionaries
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: forEachUntil Iterable"));
            let [action, values]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: forEachUntil source arity"));
            V::effect(
                Instruction::Defer,
                vec![V::fun(vec![dictionary, action, values], |c, _| {
                    let iterator = c[0].field("iterate").apply(c[2].clone());
                    native_effect_for_each_until_step(c[1].clone(), iterator)
                })],
            )
        }
        "std/effect::ScheduleStop" => V::adt("std/effect::ScheduleStop", V::Unit),
        "std/effect::ScheduleContinue" => {
            V::adt("std/effect::ScheduleContinue", arguments[0].clone())
        }
        "std/effect::NegativeRecurrences" => {
            V::adt("std/effect::NegativeRecurrences", arguments[0].clone())
        }
        "std/effect::schedule" => V::adt("std/effect::Schedule", arguments[0].clone()),
        "std/effect::whileInput" => V::adt(
            "std/effect::Schedule",
            V::fun(vec![arguments[0].clone()], |c, _count| {
                V::fun(vec![c[0].clone()], |c, input| {
                    if c[0].apply(input).boolean() {
                        V::adt("std/effect::ScheduleContinue", native_duration(0))
                    } else {
                        V::adt("std/effect::ScheduleStop", V::Unit)
                    }
                })
            }),
        ),
        "std/effect::recurs" | "std/effect::spaced" => {
            let additional = native_effect_int(&arguments[0]);
            if additional < 0 {
                return V::adt(
                    "std/prelude::Left",
                    V::adt("std/effect::NegativeRecurrences", V::Int(additional)),
                );
            }
            let delay = arguments
                .get(1)
                .cloned()
                .unwrap_or_else(|| native_duration(0));
            V::adt(
                "std/prelude::Right",
                V::adt(
                    "std/effect::Schedule",
                    V::fun(vec![V::Int(additional), delay], |c, count| {
                        V::fun(vec![c[0].clone(), c[1].clone(), count], |c, _input| {
                            if native_effect_int(&c[2]) <= native_effect_int(&c[0]) {
                                V::adt("std/effect::ScheduleContinue", c[1].clone())
                            } else {
                                V::adt("std/effect::ScheduleStop", V::Unit)
                            }
                        })
                    }),
                ),
            )
        }
        "std/effect::retry" | "std/effect::repeat" => {
            let [policy, effect]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: {name} source arity"));
            native_scheduled(name == "std/effect::retry", policy.payload(), effect, 1)
        }
        "std/effect::timeout" => {
            assert!(dictionaries.is_empty());
            let [duration, effect]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: timeout source arity"));
            // The source is the left side, so it wins a tie with the timer.
            let source = V::bind(
                effect,
                V::fun(vec![], |_, value| {
                    native_operation("effect.succeed", vec![V::adt("std/prelude::Just", value)])
                }),
            );
            let expired = native_effect_then(
                native_clock_operation("std/clock::sleep", vec![duration]),
                native_operation(
                    "effect.succeed",
                    vec![V::adt("std/prelude::Nothing", V::Unit)],
                ),
            );
            native_race(source, expired)
        }
        "std/effect::timeoutFail" => {
            assert!(dictionaries.is_empty());
            let [error, duration, effect]: [V; 3] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: timeoutFail source arity"));
            let expired = native_effect_then(
                native_clock_operation("std/clock::sleep", vec![duration]),
                native_operation("effect.fail", vec![error]),
            );
            native_race(effect, expired)
        }
        "std/effect::race" => {
            assert!(dictionaries.is_empty());
            let [left, right]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: race source arity"));
            native_race(left, right)
        }
        "std/effect::NonPositiveParallelism" => {
            V::adt("std/effect::NonPositiveParallelism", arguments[0].clone())
        }
        "std/effect::parallelism" => {
            assert!(dictionaries.is_empty());
            let value = native_effect_int(&arguments[0]);
            if value > 0 {
                V::adt(
                    "std/prelude::Right",
                    V::adt("std/effect::Parallelism", V::Int(value)),
                )
            } else {
                V::adt(
                    "std/prelude::Left",
                    V::adt("std/effect::NonPositiveParallelism", V::Int(value)),
                )
            }
        }
        "std/effect::unboundedParallelism" => {
            assert!(dictionaries.is_empty());
            V::adt("std/effect::Parallelism", V::Int(i64::MAX))
        }
        "std/effect::parallel" => {
            assert!(dictionaries.is_empty());
            let [effects]: [V; 1] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: parallel source arity"));
            V::effect(
                Instruction::Defer,
                vec![V::fun(vec![effects], |c, _| {
                    let V::Array(effects) = &c[0] else {
                        panic!("Rust ABI: parallel requires an Array")
                    };
                    native_traverse_parallel(
                        i64::MAX,
                        V::fun(vec![], |_, effect| effect),
                        effects.get().clone(),
                        false,
                    )
                })],
            )
        }
        "std/effect::forEachParallel" | "std/effect::traverseParallel" => {
            let [reducible]: [V; 1] = dictionaries
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: {name} Reducible"));
            let [concurrency, action, values]: [V; 3] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: {name} source arity"));
            assert!(
                concurrency.tagged("std/effect::Parallelism"),
                "Rust ABI: {name} Parallelism"
            );
            V::effect(
                Instruction::Defer,
                vec![V::fun(
                    vec![
                        reducible,
                        concurrency.payload(),
                        action,
                        values,
                        V::Bool(name == "std/effect::forEachParallel"),
                    ],
                    |c, _| {
                        // The values are collected when the Effect runs, as in TS.
                        let prepend = V::fun(vec![], |_, items| {
                            V::fun(vec![items], |c, value| V::list_cons(value, c[0].clone()))
                        });
                        let mut cursor = c[0]
                            .field("reduce")
                            .apply(V::ListEmpty)
                            .apply(prepend)
                            .apply(c[3].clone());
                        let mut items = Vec::new();
                        while let Some(cell) = cursor.list_cell() {
                            items.push(cell.head.clone());
                            let tail = cell.tail.clone();
                            cursor = tail;
                        }
                        items.reverse();
                        native_traverse_parallel(
                            native_effect_int(&c[1]),
                            c[2].clone(),
                            items,
                            c[4].boolean(),
                        )
                    },
                )],
            )
        }
        _ => panic!("Rust ABI: unsupported Effect control {name}"),
    }
}

fn native_effect_for_each_until_step(action: V, iterator: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![action, iterator], |c, _| {
            let pulled = native_iterator_operation("std/iterator::next", vec![c[1].clone()]);
            if pulled.tagged("std/prelude::Nothing") {
                return native_operation("effect.succeed", vec![V::Unit]);
            }
            assert!(
                pulled.tagged("std/prelude::Just"),
                "Rust ABI: forEachUntil Maybe"
            );
            let V::Tuple(pair) = pulled.payload() else {
                panic!("Rust ABI: forEachUntil pair")
            };
            let [value, rest] = pair.get().as_slice() else {
                panic!("Rust ABI: forEachUntil pair arity")
            };
            V::bind(
                c[0].apply(value.clone()),
                V::fun(vec![c[0].clone(), rest.clone()], |c, control| {
                    if control.tagged("std/effect::Break") {
                        native_operation("effect.succeed", vec![V::Unit])
                    } else {
                        assert!(
                            control.tagged("std/effect::Continue"),
                            "Rust ABI: forEachUntil LoopControl"
                        );
                        native_effect_for_each_until_step(c[0].clone(), c[1].clone())
                    }
                }),
            )
        })],
    )
}

#[cfg(test)]
mod effect_control_tests {
    use super::*;

    fn operation(name: &str, arguments: Vec<V>) -> V {
        native_effect_control(name, vec![], arguments)
    }
    fn attempt(plan: V) -> V {
        operation("std/effect::attempt", vec![plan])
    }
    fn succeed(value: V) -> V {
        native_operation("effect.succeed", vec![value])
    }
    fn increment(counter: &V) {
        counter.write_reference(binary("+", counter.read_reference(), V::Int(1)));
    }
    fn finish() {
        clear_dictionaries();
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn from_maybe_and_attempt_retain_identical_payloads_and_rerun_cold_effects() {
        enable_cycle_collection();
        for missing in [false, true] {
            let error = V::reference(V::Int(9));
            let payload = V::reference(V::Int(42));
            let plan = operation(
                "std/effect::fromMaybe",
                vec![
                    error.clone(),
                    V::adt(
                        if missing {
                            "std/prelude::Nothing"
                        } else {
                            "std/prelude::Just"
                        },
                        if missing { V::Unit } else { payload.clone() },
                    ),
                ],
            );
            let captured = attempt(plan);
            for _ in 0..2 {
                let result = NativeContext::default()
                    .root(captured.clone())
                    .ok()
                    .unwrap();
                assert!(result.tagged(if missing {
                    "std/prelude::Left"
                } else {
                    "std/prelude::Right"
                }));
                assert_eq!(
                    result.payload().node_id(),
                    if missing {
                        error.node_id()
                    } else {
                        payload.node_id()
                    }
                );
                assert_eq!(
                    result.payload().read_reference().render(),
                    if missing { "9" } else { "42" }
                );
            }
            drop((error, payload, captured));
            finish();
        }
        let counter = V::reference(V::Int(0));
        let plan = attempt(V::leaf(vec![counter.clone()], |c, _| {
            increment(&c[0]);
            Ok(c[0].read_reference())
        }));
        assert_eq!(counter.read_reference().render(), "0");
        for expected in ["1", "2"] {
            assert_eq!(
                NativeContext::default()
                    .root(plan.clone())
                    .ok()
                    .unwrap()
                    .payload()
                    .render(),
                expected
            );
        }
        drop((counter, plan));
        finish();
    }

    #[test]
    fn from_maybe_success_does_not_keep_the_unused_failure_alive() {
        enable_cycle_collection();
        let unused = V::reference(V::Unit);
        let id = unused.node_id().unwrap();
        let plan = operation(
            "std/effect::fromMaybe",
            vec![unused, V::adt("std/prelude::Just", V::Unit)],
        );
        assert!(!NODES.with(|nodes| nodes.borrow().contains_key(&id)));
        assert!(matches!(NativeContext::default().root(plan), Ok(V::Unit)));
        finish();
    }

    #[test]
    fn attempt_propagates_defects_cancellation_and_finalizer_defects() {
        enable_cycle_collection();
        for (plan, defect) in [
            (native_effect_die(V::text("body defect")), true),
            (V::leaf(vec![], |_, _| Err(NativeExit::Cancelled)), false),
            (
                V::leaf(vec![], |_, context| {
                    context.cancelled = true;
                    Ok(V::Unit)
                }),
                false,
            ),
            (
                V::leaf(vec![], |_, context| {
                    context.cancelled = true;
                    Err(NativeExit::failure(V::text("typed")))
                }),
                false,
            ),
        ] {
            match NativeContext::default().root(attempt(plan)) {
                Err(NativeExit::Defect(errors)) if defect => {
                    assert_eq!(errors[0].value, "body defect")
                }
                Err(NativeExit::Cancelled) if !defect => {}
                _ => panic!("attempt changed the exit kind"),
            }
        }
        let acquire = native_operation(
            "std/effect::acquireRelease",
            vec![
                succeed(V::Unit),
                V::fun(vec![], |_, _| native_effect_die(V::text("release defect"))),
            ],
        );
        let body = V::bind(
            acquire,
            V::fun(vec![], |_, _| {
                native_operation("effect.fail", vec![V::text("typed")])
            }),
        );
        let scoped = native_operation("std/effect::scoped", vec![body]);
        let Err(NativeExit::Defect(errors)) = NativeContext::default().root(attempt(scoped)) else {
            panic!("attempt must propagate cleanup defects")
        };
        assert_eq!(
            errors
                .iter()
                .map(|error| error.value.as_str())
                .collect::<Vec<_>>(),
            ["release defect"]
        );
        drop(errors);
        finish();
    }

    #[test]
    fn for_each_until_is_cold_replayable_and_never_pulls_after_break() {
        enable_cycle_collection();
        let iterates = V::reference(V::Int(0));
        let pulls = V::reference(V::Int(0));
        let calls = V::reference(V::Int(0));
        let dictionary = V::dict(vec![(
            "iterate",
            V::fun(vec![iterates.clone(), pulls.clone()], |c, _| {
                increment(&c[0]);
                native_iterator_unfold(
                    V::fun(vec![c[1].clone()], |c, state| {
                        increment(&c[0]);
                        let V::Int(n) = state else { panic!() };
                        assert!(n <= 3, "pulled after Break");
                        V::adt(
                            "std/prelude::Just",
                            V::Tuple(Shared::new(vec![V::Int(n), V::Int(n + 1)])),
                        )
                    }),
                    V::Int(1),
                )
            }),
        )]);
        let action = V::fun(vec![calls.clone()], |c, value| {
            V::leaf(vec![c[0].clone(), value], |c, _| {
                increment(&c[0]);
                Ok(operation(
                    if c[1].render() == "3" {
                        "std/effect::Break"
                    } else {
                        "std/effect::Continue"
                    },
                    vec![],
                ))
            })
        });
        let plan = native_effect_control(
            "std/effect::forEachUntil",
            vec![dictionary],
            vec![action, V::Unit],
        );
        for count in ["0", "3", "6"] {
            assert_eq!(pulls.read_reference().render(), count);
            assert_eq!(calls.read_reference().render(), count);
            if count != "6" {
                assert!(matches!(
                    NativeContext::default().root(plan.clone()),
                    Ok(V::Unit)
                ));
            }
        }
        assert_eq!(iterates.read_reference().render(), "2");
        drop((plan, iterates, pulls, calls));
        finish();
    }

    #[test]
    fn for_each_until_stops_on_failure_defect_or_cancellation_and_releases_resources() {
        enable_cycle_collection();
        for outcome in ["failure", "defect", "cancelled"] {
            let calls = V::reference(V::Int(0));
            let releases = V::reference(V::Int(0));
            let action = V::fun(
                vec![calls.clone(), releases.clone(), V::text(outcome)],
                |c, value| {
                    let acquire = native_operation(
                        "std/effect::acquireRelease",
                        vec![
                            succeed(V::Unit),
                            V::fun(vec![c[1].clone()], |c, _| {
                                V::leaf(c.to_vec(), |c, context| {
                                    assert!(context.masked);
                                    increment(&c[0]);
                                    Ok(V::Unit)
                                })
                            }),
                        ],
                    );
                    V::bind(
                        acquire,
                        V::fun(vec![c[0].clone(), c[2].clone(), value], |c, _| {
                            V::leaf(c.to_vec(), |c, context| {
                                increment(&c[0]);
                                if c[2].render() != "2" {
                                    return Ok(operation("std/effect::Continue", vec![]));
                                }
                                match c[1].render().as_str() {
                                    "failure" => Err(NativeExit::failure(c[0].clone())),
                                    "defect" => {
                                        Err(NativeExit::defects(vec!["action defect".into()]))
                                    }
                                    _ => {
                                        context.cancelled = true;
                                        Ok(operation("std/effect::Continue", vec![]))
                                    }
                                }
                            })
                        }),
                    )
                },
            );
            let plan = native_effect_control(
                "std/effect::forEachUntil",
                vec![native_iterable_dictionary("std/array::Iterable")],
                vec![
                    action,
                    V::Array(Shared::new(vec![V::Int(1), V::Int(2), V::Int(3)])),
                ],
            );
            let result = NativeContext::default().root(attempt(plan));
            match result {
                Ok(value) if outcome == "failure" => {
                    assert!(value.tagged("std/prelude::Left"));
                    assert_eq!(value.payload().node_id(), calls.node_id());
                }
                Err(NativeExit::Defect(errors)) if outcome == "defect" => {
                    assert_eq!(errors[0].value, "action defect")
                }
                Err(NativeExit::Cancelled) if outcome == "cancelled" => {}
                _ => panic!("wrong loop outcome: {outcome}"),
            }
            assert_eq!(calls.read_reference().render(), "2");
            assert_eq!(releases.read_reference().render(), "2");
            drop((calls, releases));
            finish();
        }
    }

    #[test]
    fn for_each_until_does_not_access_an_empty_or_precancelled_input() {
        enable_cycle_collection();
        let action = V::fun(vec![], |_, _| panic!("must not call empty action"));
        let plan = native_effect_control(
            "std/effect::forEachUntil",
            vec![native_iterable_dictionary("std/array::Iterable")],
            vec![action.clone(), V::Array(Shared::new(vec![]))],
        );
        assert!(matches!(NativeContext::default().root(plan), Ok(V::Unit)));
        let dictionary = V::dict(vec![(
            "iterate",
            V::fun(vec![], |_, _| panic!("must not iterate after cancellation")),
        )]);
        let plan = native_effect_control(
            "std/effect::forEachUntil",
            vec![dictionary],
            vec![action, V::Unit],
        );
        assert!(matches!(
            NativeContext {
                cancelled: true,
                ..NativeContext::default()
            }
            .root(attempt(plan)),
            Err(NativeExit::Cancelled)
        ));
        finish();
    }

    #[test]
    fn for_each_until_drops_captured_ref_cycles_after_each_defect_stage() {
        enable_cycle_collection();
        for stage in ["iterate", "next", "construct", "execute"] {
            let cell = V::reference(V::Unit);
            let captures = vec![cell.clone(), V::text(stage)];
            let dictionary = V::dict(vec![(
                "iterate",
                V::fun(captures.clone(), |c, _| {
                    assert_ne!(c[1].render(), "iterate", "iterate defect");
                    native_iterator_unfold(
                        V::fun(c.to_vec(), |c, state| {
                            assert_ne!(c[1].render(), "next", "next defect");
                            V::adt(
                                "std/prelude::Just",
                                V::Tuple(Shared::new(vec![state, V::Unit])),
                            )
                        }),
                        V::Int(1),
                    )
                }),
            )]);
            let action = V::fun(captures, |c, _| {
                assert_ne!(c[1].render(), "construct", "construct defect");
                V::leaf(c.to_vec(), |_, _| {
                    Err(NativeExit::defects(vec!["execute defect".into()]))
                })
            });
            cell.write_reference(V::Tuple(Shared::new(vec![
                dictionary.clone(),
                action.clone(),
            ])));
            let plan = native_effect_control(
                "std/effect::forEachUntil",
                vec![dictionary],
                vec![action, V::Unit],
            );
            let Err(NativeExit::Defect(errors)) = NativeContext::default().root(attempt(plan))
            else {
                panic!("loop defect became a value")
            };
            assert_eq!(errors.len(), 1);
            assert!(errors[0].value.contains(&format!("{stage} defect")));
            drop((cell, errors));
            assert!(collect_cycles().unwrap().reclaimed > 0);
            finish();
        }
    }

    #[test]
    fn for_each_until_runs_a_long_input_with_bounded_frames_and_live_cursor_state() {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                enable_cycle_collection();
                let iterator = native_iterator_unfold(
                    V::fun(vec![], |_, state| {
                        let V::Int(n) = state else { panic!() };
                        assert!(LIVE.with(Cell::get) < 64);
                        if n == 100_000 {
                            V::adt("std/prelude::Nothing", V::Unit)
                        } else {
                            V::adt(
                                "std/prelude::Just",
                                V::Tuple(Shared::new(vec![V::Int(n), V::Int(n + 1)])),
                            )
                        }
                    }),
                    V::Int(0),
                );
                let plan = native_effect_control(
                    "std/effect::forEachUntil",
                    vec![native_iterable_dictionary("std/iterator::Iterable")],
                    vec![
                        V::fun(vec![], |_, _| {
                            succeed(operation("std/effect::Continue", vec![]))
                        }),
                        iterator,
                    ],
                );
                let mut context = NativeContext::default();
                assert!(matches!(context.root(plan), Ok(V::Unit)));
                assert!(context.peak_frames < 8, "{}", context.peak_frames);
                finish();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn repeated_races_leave_no_fibers_in_the_caller_scope() {
        enable_cycle_collection();
        let owned = V::reference(V::Int(-1));
        let mut plan = V::leaf(vec![owned.clone()], |c, context| {
            let scope = context.scopes.last().expect("caller scope");
            let count = scope.children.len() + scope.finalizers.len();
            c[0].write_reference(V::Int(count as i64));
            Ok(V::Unit)
        });
        for index in 0..3 {
            let race = operation(
                "std/effect::race",
                vec![succeed(V::Int(index)), succeed(V::Int(index + 10))],
            );
            plan = native_effect_then(race, plan);
        }
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert!(matches!(owned.read_reference(), V::Int(0)));
        drop(owned);
        finish();
    }

    fn array(values: Vec<V>) -> V {
        V::Array(Shared::new(values))
    }

    #[test]
    fn parallel_keeps_input_order_and_the_lowest_failure_of_one_turn() {
        enable_cycle_collection();
        let all = operation(
            "std/effect::parallel",
            vec![array(vec![
                succeed(V::Int(1)),
                succeed(V::Int(2)),
                succeed(V::Int(3)),
            ])],
        );
        // A cold Effect: each run starts its Fibers again.
        for _ in 0..2 {
            let result = NativeContext::default().root(all.clone()).ok().unwrap();
            assert_eq!(result.render(), "[1, 2, 3]");
        }
        let failing = operation(
            "std/effect::parallel",
            vec![array(vec![
                succeed(V::Int(1)),
                native_operation("effect.fail", vec![V::Int(8)]),
                native_operation("effect.fail", vec![V::Int(9)]),
            ])],
        );
        let Err(NativeExit::Failure(failure)) = NativeContext::default().root(failing) else {
            panic!("parallel failure")
        };
        assert!(matches!(failure.value, V::Int(8)));
        let empty = operation("std/effect::parallel", vec![array(vec![])]);
        let result = NativeContext::default().root(empty).ok().unwrap();
        assert_eq!(result.render(), "[]");
        drop((all, result));
        finish();
    }

    fn after(steps: usize, end: V) -> V {
        (0..steps).fold(end, |end, _| native_effect_then(succeed(V::Unit), end))
    }

    #[test]
    fn ties_of_one_turn_ignore_the_steps_each_side_takes() {
        enable_cycle_collection();
        let int = |value| succeed(V::Int(value));
        let yielded =
            |end| native_effect_then(native_operation("std/effect::yieldNow", vec![V::Unit]), end);
        let race = |left, right| operation("std/effect::race", vec![left, right]);
        for (plan, expected) in [
            (race(after(40, int(1)), int(2)), 1),
            (race(int(1), after(40, int(2))), 1),
            (race(yielded(int(1)), after(40, int(2))), 2),
            (race(after(40, int(1)), yielded(int(2))), 1),
            // Interrupting the loser of the inner race is no checkpoint.
            (race(race(after(9, int(1)), after(40, int(3))), int(2)), 1),
            (race(race(yielded(int(1)), yielded(int(3))), int(2)), 2),
        ] {
            let result = NativeContext::default().root(plan).ok().unwrap();
            assert!(
                matches!(result, V::Int(found) if found == expected),
                "{} is not {expected}",
                result.render()
            );
        }
        let failing = |value| native_operation("effect.fail", vec![V::Int(value)]);
        for (effects, expected) in [
            (vec![after(40, failing(1)), failing(2)], 1),
            (vec![failing(1), after(40, failing(2))], 1),
            (
                vec![after(40, int(1)), after(20, failing(2)), failing(3)],
                2,
            ),
            (vec![yielded(failing(1)), after(5, failing(2))], 2),
        ] {
            let plan = operation("std/effect::parallel", vec![array(effects)]);
            let Err(NativeExit::Failure(failure)) = NativeContext::default().root(plan) else {
                panic!("parallel failure")
            };
            assert!(matches!(failure.value, V::Int(found) if found == expected));
        }
        finish();
    }

    // Every Fiber ends in one turn, so all of them are noted before any result
    // is read.
    #[test]
    fn many_parallel_fibers_of_one_turn_keep_input_order() {
        enable_cycle_collection();
        let count = 20_000;
        let action = V::fun(vec![], |_, value| {
            native_operation("effect.succeed", vec![value])
        });
        let plan = native_traverse_parallel(
            i64::MAX,
            action.clone(),
            (0..count).map(V::Int).collect(),
            false,
        );
        let result = NativeContext::default().root(plan).ok().unwrap();
        let V::Array(results) = &result else {
            panic!("parallel results")
        };
        assert_eq!(results.get().len(), count as usize);
        for (index, value) in results.get().iter().enumerate() {
            assert!(matches!(value, V::Int(found) if *found == index as i64));
        }
        drop((result, action));
        finish();
    }

    #[test]
    fn a_parallel_limit_bounds_the_running_fibers_and_leaves_none_behind() {
        enable_cycle_collection();
        let running = V::reference(V::Int(0));
        let peak = V::reference(V::Int(0));
        // Each action counts itself in, yields so others may start, and out.
        let action = V::fun(vec![running.clone(), peak.clone()], |c, value| {
            let enter = V::leaf(vec![c[0].clone(), c[1].clone()], |c, _| {
                let now = native_effect_int(&c[0].read_reference()) + 1;
                c[0].write_reference(V::Int(now));
                if now > native_effect_int(&c[1].read_reference()) {
                    c[1].write_reference(V::Int(now));
                }
                Ok(V::Unit)
            });
            let leave = V::leaf(vec![c[0].clone(), value], |c, _| {
                let now = native_effect_int(&c[0].read_reference()) - 1;
                c[0].write_reference(V::Int(now));
                Ok(c[1].clone())
            });
            native_effect_then(
                enter,
                native_effect_then(
                    native_operation("std/effect::yieldNow", vec![V::Unit]),
                    leave,
                ),
            )
        });
        let values = (0..7).map(V::Int).collect::<Vec<_>>();
        for (limit, expected) in [(2, 2), (i64::MAX, 7)] {
            peak.write_reference(V::Int(0));
            let plan = native_traverse_parallel(limit, action.clone(), values.clone(), false);
            let mut context = NativeContext::default();
            let result = context.root(plan).ok().unwrap();
            assert_eq!(result.render(), "[0, 1, 2, 3, 4, 5, 6]");
            assert!(matches!(peak.read_reference(), V::Int(found) if found == expected));
            assert!(matches!(running.read_reference(), V::Int(0)));
            assert!(context.scopes.iter().all(|scope| scope.children.is_empty()));
        }
        assert!(operation("std/effect::parallelism", vec![V::Int(0)]).tagged("std/prelude::Left"));
        assert!(operation("std/effect::parallelism", vec![V::Int(3)]).tagged("std/prelude::Right"));
        drop((running, peak, action, values));
        finish();
    }
}

fn native_effect_then(first: V, next: V) -> V {
    V::bind(first, V::fun(vec![next], |c, _| c[0].clone()))
}

// `effect`, which records `side` in `finished` when it ends in any way. The
// first record wins, so the side that ends first is the one recorded.
fn native_race_side(effect: V, finished: V, side: i64) -> V {
    let signal = V::fun(vec![finished, V::Int(side)], |c, _| {
        native_effect_then(
            native_operation("std/deferred::succeed", vec![c[1].clone(), c[0].clone()]),
            native_operation("effect.succeed", vec![V::Unit]),
        )
    });
    native_operation(
        "std/effect::scoped",
        vec![native_effect_then(
            native_operation(
                "std/effect::acquireRelease",
                vec![native_operation("effect.succeed", vec![V::Unit]), signal],
            ),
            effect,
        )],
    )
}

// Runs both Effects as Fibers and returns the first that ends with a success
// or failure. When the right side ends first and the left one can still end in
// the same turn, the left one is waited for and wins. The loser is cancelled
// and its finalizers finish before the result. Both Fibers have ended when the
// result is ready, so the race closes its own scope and leaves no Fiber in the
// caller's scope.
fn native_race(left: V, right: V) -> V {
    native_operation("std/effect::scoped", vec![native_race_fibers(left, right)])
}

fn native_race_fibers(left: V, right: V) -> V {
    V::bind(
        native_operation("std/deferred::make", vec![V::Unit]),
        V::fun(vec![left, right], |c, finished| {
            let left = native_race_side(c[0].clone(), finished.clone(), 0);
            let right = native_race_side(c[1].clone(), finished.clone(), 1);
            // Both sides start in one turn, as TS starts them at once.
            V::bind(
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::ForkAll),
                    vec![V::Array(Shared::new(vec![left, right]))],
                ),
                V::fun(vec![finished], |c, fibers| {
                    let V::Array(fibers) = fibers else {
                        panic!("Rust ABI: ForkAll result")
                    };
                    let left = fibers.get()[0].clone();
                    let right = fibers.get()[1].clone();
                    V::bind(
                        native_await_owned(
                            c[0].clone(),
                            V::Array(Shared::new(vec![left.clone(), right.clone()])),
                        ),
                        V::fun(vec![left, right], |c, side| {
                            if matches!(side, V::Int(0)) {
                                return native_race_end(c[0].clone(), c[1].clone());
                            }
                            V::bind(
                                native_ends_in_turn(c[0].clone(), c[1].clone()),
                                V::fun(vec![c[0].clone(), c[1].clone()], |c, tied| {
                                    let (left, right) = (c[0].clone(), c[1].clone());
                                    if tied.boolean() {
                                        native_race_end(left, right)
                                    } else {
                                        native_race_end(right, left)
                                    }
                                }),
                            )
                        }),
                    )
                }),
            )
        }),
    )
}

fn native_race_end(winner: V, loser: V) -> V {
    native_effect_then(
        native_operation("std/effect::interrupt", vec![loser]),
        native_operation("std/effect::join", vec![winner]),
    )
}

// Waits on `deferred`, which one of the caller's own `fibers` completes.
fn native_await_owned(deferred: V, fibers: V) -> V {
    V::effect(
        Instruction::Concurrent(ConcurrentOperation::AwaitOwned),
        vec![deferred, fibers],
    )
}

// Whether `fiber` ends no later than the turn in which `ended` ended.
fn native_ends_in_turn(fiber: V, ended: V) -> V {
    V::effect(
        Instruction::Concurrent(ConcurrentOperation::EndsInTurn),
        vec![fiber, ended],
    )
}

// The state of one parallel traversal run. Every slot starts empty and holds
// its result once its Fiber succeeded.
const PARALLEL_ACTION: usize = 0;
const PARALLEL_VALUES: usize = 1;
const PARALLEL_SLOTS: usize = 2;
// The indices of the Fibers that ended, last one first: Unit, or a pair of an
// index and those before it. Adding one does not copy the others.
const PARALLEL_FINISHED: usize = 3;
// The Deferred the traversal waits on, or Unit while it does not wait.
const PARALLEL_WAKE: usize = 4;
const PARALLEL_NEXT: usize = 5;
const PARALLEL_ACTIVE: usize = 6;
const PARALLEL_LIMIT: usize = 7;
const PARALLEL_UNIT: usize = 8;
// A reference for each value, which holds its Fiber until it succeeded.
const PARALLEL_FIBERS: usize = 9;

fn native_parallel_part(state: &V, part: usize) -> V {
    let V::Tuple(parts) = state else {
        panic!("Rust ABI: parallel state")
    };
    parts.get()[part].clone()
}

fn native_parallel_entry(state: &V, part: usize, index: i64) -> V {
    let V::Array(entries) = native_parallel_part(state, part) else {
        panic!("Rust ABI: parallel entries")
    };
    entries.get()[index as usize].clone()
}

fn native_parallel_count(state: &V, part: usize) -> i64 {
    native_effect_int(&native_parallel_part(state, part).read_reference())
}

// Runs `action` on every value as its own Fiber, at most `limit` at a time,
// starting them in input order. The results keep the input order. After a
// failure, the Fibers of lower input indices that can still end in the same
// turn are waited for, and the failure of the lowest index wins. A cancelled
// Fiber cancels the traversal only when no Fiber seen with it failed. A failure, a Defect or the traversal's own cancellation
// cancels the Fibers still running, and their finalizers finish before it
// ends, because the traversal closes its own scope.
fn native_traverse_parallel(limit: i64, action: V, values: Vec<V>, unit: bool) -> V {
    let empty = || {
        V::Array(Shared::new(
            values.iter().map(|_| V::reference(V::Unit)).collect(),
        ))
    };
    let (slots, fibers) = (empty(), empty());
    let state = V::Tuple(Shared::new(vec![
        action,
        V::Array(Shared::new(values)),
        slots,
        V::reference(V::Unit),
        V::reference(V::Unit),
        V::reference(V::Int(0)),
        V::reference(V::Int(0)),
        V::Int(limit),
        V::Bool(unit),
        fibers,
    ]));
    native_operation("std/effect::scoped", vec![native_parallel_step(state)])
}

// Starts Fibers up to the limit, then waits for one to end.
fn native_parallel_step(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            let next = native_parallel_count(state, PARALLEL_NEXT);
            let active = native_parallel_count(state, PARALLEL_ACTIVE);
            let V::Array(values) = native_parallel_part(state, PARALLEL_VALUES) else {
                panic!("Rust ABI: parallel values")
            };
            let limit = native_effect_int(&native_parallel_part(state, PARALLEL_LIMIT));
            let remaining = values.get().len() as i64 - next;
            let count = remaining.min(limit - active);
            if count > 0 {
                native_parallel_part(state, PARALLEL_NEXT).write_reference(V::Int(next + count));
                native_parallel_part(state, PARALLEL_ACTIVE)
                    .write_reference(V::Int(active + count));
                let action = native_parallel_part(state, PARALLEL_ACTION);
                let children = (next..next + count)
                    .map(|index| {
                        let effect = action.apply(values.get()[index as usize].clone());
                        native_parallel_child(effect, state.clone(), index)
                    })
                    .collect();
                // All of them start in one turn, as TS starts them at once.
                return V::bind(
                    V::effect(
                        Instruction::Concurrent(ConcurrentOperation::ForkAll),
                        vec![V::Array(Shared::new(children))],
                    ),
                    V::fun(vec![state.clone(), V::Int(next)], |c, fibers| {
                        let V::Array(fibers) = fibers else {
                            panic!("Rust ABI: ForkAll result")
                        };
                        let first = native_effect_int(&c[1]);
                        for (offset, fiber) in fibers.get().iter().enumerate() {
                            native_parallel_entry(&c[0], PARALLEL_FIBERS, first + offset as i64)
                                .write_reference(fiber.clone());
                        }
                        native_parallel_step(c[0].clone())
                    }),
                );
            }
            if active == 0 {
                if native_parallel_part(state, PARALLEL_UNIT).boolean() {
                    return native_operation("effect.succeed", vec![V::Unit]);
                }
                let V::Array(slots) = native_parallel_part(state, PARALLEL_SLOTS) else {
                    panic!("Rust ABI: parallel slots")
                };
                let results = slots.get().iter().map(V::read_reference).collect();
                return native_operation("effect.succeed", vec![V::Array(Shared::new(results))]);
            }
            V::bind(
                native_operation("std/deferred::make", vec![V::Unit]),
                V::fun(vec![state.clone()], |c, wake| {
                    // A Fiber that ends from now on completes `wake`, so one
                    // that ends before the wait below starts is not missed.
                    native_parallel_part(&c[0], PARALLEL_WAKE).write_reference(wake.clone());
                    let finished = native_parallel_part(&c[0], PARALLEL_FINISHED).read_reference();
                    if !matches!(finished, V::Unit) {
                        return native_parallel_settle(c[0].clone());
                    }
                    V::bind(
                        native_await_owned(wake, native_parallel_part(&c[0], PARALLEL_FIBERS)),
                        V::fun(vec![c[0].clone()], |c, _| {
                            native_parallel_settle(c[0].clone())
                        }),
                    )
                }),
            )
        })],
    )
}

// `effect`, which records `index` as ended and wakes the traversal when it
// ends in any way, after its own finalizers.
fn native_parallel_child(effect: V, state: V, index: i64) -> V {
    let signal = V::fun(vec![state, V::Int(index)], |c, _| {
        V::bind(
            V::leaf(vec![c[0].clone(), c[1].clone()], |c, _| {
                let finished = native_parallel_part(&c[0], PARALLEL_FINISHED);
                let before = finished.read_reference();
                finished.write_reference(V::Tuple(Shared::new(vec![c[1].clone(), before])));
                Ok(native_parallel_part(&c[0], PARALLEL_WAKE).read_reference())
            }),
            V::fun(vec![], |_, wake| {
                if matches!(wake, V::Unit) {
                    return native_operation("effect.succeed", vec![V::Unit]);
                }
                native_effect_then(
                    native_operation("std/deferred::succeed", vec![V::Unit, wake]),
                    native_operation("effect.succeed", vec![V::Unit]),
                )
            }),
        )
    });
    native_operation(
        "std/effect::scoped",
        vec![native_effect_then(
            native_operation(
                "std/effect::acquireRelease",
                vec![native_operation("effect.succeed", vec![V::Unit]), signal],
            ),
            effect,
        )],
    )
}

// Takes the Fibers that ended, in the order they ended, and waits for their
// exits.
fn native_parallel_settle(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            let finished = native_parallel_part(state, PARALLEL_FINISHED);
            let mut indices = vec![];
            let mut ended = finished.read_reference();
            while let V::Tuple(pair) = &ended {
                indices.push(pair.get()[0].clone());
                let before = pair.get()[1].clone();
                ended = before;
            }
            indices.reverse();
            finished.write_reference(V::Unit);
            native_parallel_part(state, PARALLEL_WAKE).write_reference(V::Unit);
            native_parallel_collect(vec![
                state.clone(),
                V::Array(Shared::new(indices)),
                V::Int(0),
                V::adt("std/prelude::Nothing", V::Unit),
                V::Bool(false),
            ])
        })],
    )
}

// Waits for the exit of each ended Fiber from `position` on. A failure ends
// the traversal, after the ties of its turn; otherwise a cancelled Fiber cancels
// it; otherwise the results are stored and more Fibers start.
fn native_parallel_collect(parts: Vec<V>) -> V {
    let [state, indices, position, failure, cancelled]: [V; 5] = parts
        .try_into()
        .unwrap_or_else(|_| panic!("Rust ABI: parallel collect"));
    let V::Array(list) = &indices else {
        panic!("Rust ABI: parallel indices")
    };
    let position_value = native_effect_int(&position) as usize;
    if position_value == list.get().len() {
        if failure.tagged("std/prelude::Just") {
            return native_parallel_fail(state, failure.payload(), 0);
        }
        if cancelled.boolean() {
            return V::leaf(vec![], |_, context| {
                context.cancelled = true;
                Err(NativeExit::Cancelled)
            });
        }
        let active = native_parallel_count(&state, PARALLEL_ACTIVE);
        native_parallel_part(&state, PARALLEL_ACTIVE)
            .write_reference(V::Int(active - list.get().len() as i64));
        return native_parallel_step(state);
    }
    let index = native_effect_int(&list.get()[position_value]);
    let fiber = native_parallel_entry(&state, PARALLEL_FIBERS, index).read_reference();
    V::bind(
        native_operation("std/effect::await", vec![fiber]),
        V::fun(
            vec![state, indices, position, failure, cancelled, V::Int(index)],
            |c, exit| {
                let mut failure = c[3].clone();
                let mut cancelled = c[4].clone();
                if exit.tagged("std/effect::FiberSucceeded") {
                    let index = native_effect_int(&c[5]);
                    native_parallel_entry(&c[0], PARALLEL_SLOTS, index)
                        .write_reference(exit.payload());
                    native_parallel_entry(&c[0], PARALLEL_FIBERS, index).write_reference(V::Unit);
                } else if exit.tagged("std/effect::FiberFailed") {
                    if !failure.tagged("std/prelude::Just") {
                        let failed = V::Tuple(Shared::new(vec![c[5].clone(), exit.payload()]));
                        failure = V::adt("std/prelude::Just", failed);
                    }
                } else {
                    assert!(
                        exit.tagged("std/effect::FiberCancelled"),
                        "Rust ABI: parallel FiberExit"
                    );
                    cancelled = V::Bool(true);
                }
                native_parallel_collect(vec![
                    c[0].clone(),
                    c[1].clone(),
                    V::Int(native_effect_int(&c[2]) + 1),
                    failure,
                    cancelled,
                ])
            },
        ),
    )
}

// Fails with `failed`, the input index and error of the first failure, unless
// a Fiber from index `next` up to it also fails in that turn.
fn native_parallel_fail(state: V, failed: V, next: i64) -> V {
    let first = native_effect_int(&failed.index(0));
    let fiber = |index| native_parallel_entry(&state, PARALLEL_FIBERS, index).read_reference();
    let Some(index) = (next..first).find(|index| matches!(fiber(*index), V::Fiber(_))) else {
        return native_operation("effect.fail", vec![failed.index(1)]);
    };
    let (earlier, ended) = (fiber(index), fiber(first));
    V::bind(
        native_ends_in_turn(earlier.clone(), ended),
        V::fun(
            vec![state, failed, V::Int(index + 1), earlier],
            |c, tied| {
                if !tied.boolean() {
                    return native_parallel_fail(
                        c[0].clone(),
                        c[1].clone(),
                        native_effect_int(&c[2]),
                    );
                }
                V::bind(
                    native_operation("std/effect::await", vec![c[3].clone()]),
                    V::fun(c.to_vec(), |c, exit| {
                        if exit.tagged("std/effect::FiberFailed") {
                            return native_operation("effect.fail", vec![exit.payload()]);
                        }
                        native_parallel_fail(c[0].clone(), c[1].clone(), native_effect_int(&c[2]))
                    }),
                )
            },
        ),
    )
}

// Runs `effect`, then asks `decide` about each observed failure (`retry`) or
// success (`repeat`), counting observations from 1. `ScheduleContinue delay`
// waits and runs the Effect again from the start; `ScheduleStop` returns the
// observed result. A retry ends at the first success and a repeat at the
// first failure. A Defect is never observed, so it is never retried.
fn native_scheduled(retry: bool, decide: V, effect: V, count: i64) -> V {
    V::bind(
        V::effect(Instruction::Attempt, vec![effect.clone()]),
        V::fun(
            vec![decide, effect, V::Int(count), V::Bool(retry)],
            |c, observed| {
                let retry = c[3].boolean();
                let failed = observed.tagged("std/prelude::Left");
                let value = observed.payload();
                let done = if failed {
                    native_operation("effect.fail", vec![value.clone()])
                } else {
                    native_operation("effect.succeed", vec![value.clone()])
                };
                if failed != retry {
                    // A retry's success or a repeat's failure ends at once.
                    return done;
                }
                let decision = c[0].apply(c[2].clone()).apply(value);
                if decision.tagged("std/effect::ScheduleStop") {
                    return done;
                }
                native_effect_then(
                    native_clock_operation("std/clock::sleep", vec![decision.payload()]),
                    native_scheduled(
                        retry,
                        c[0].clone(),
                        c[1].clone(),
                        native_effect_int(&c[2]) + 1,
                    ),
                )
            },
        ),
    )
}

fn native_effect_int(value: &V) -> i64 {
    match value {
        V::Int(value) => *value,
        _ => panic!("Rust ABI: expected Int"),
    }
}
