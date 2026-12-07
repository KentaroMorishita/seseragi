fn native_for_each_builtin(
    kind: BuiltinCollectionKind,
    source: &V,
    mut visit: impl FnMut(V) -> std::ops::ControlFlow<()>,
) {
    match kind {
        BuiltinCollectionKind::Array => {
            let V::Array(values) = source else {
                panic!("Rust ABI: Iterable Array")
            };
            for value in values.get() {
                if visit(value.clone()).is_break() {
                    break;
                }
            }
        }
        BuiltinCollectionKind::List => {
            let mut cursor = source;
            while let Some(cell) = cursor.list_cell() {
                if visit(cell.head.clone()).is_break() {
                    break;
                }
                cursor = &cell.tail;
            }
        }
        BuiltinCollectionKind::NonEmptyList => {
            if visit(source.field("head")).is_continue() {
                let tail = source.field("tail");
                let mut cursor = &tail;
                while let Some(cell) = cursor.list_cell() {
                    if visit(cell.head.clone()).is_break() {
                        break;
                    }
                    cursor = &cell.tail;
                }
            }
        }
        BuiltinCollectionKind::Range => {
            let (V::Int(start), V::Int(end)) = (source.field("start"), source.field("end")) else {
                panic!("Rust ABI: Range Int cursor")
            };
            let inclusive = source.field("inclusive").boolean();
            if inclusive {
                if start <= end {
                    let mut current = start;
                    loop {
                        if visit(V::Int(current)).is_break() || current == end {
                            break;
                        }
                        current = checked_int_value(current + 1);
                    }
                }
            } else {
                let mut current = start;
                while current < end {
                    if visit(V::Int(current)).is_break() {
                        break;
                    }
                    current = checked_int_value(current + 1);
                }
            }
        }
        BuiltinCollectionKind::Map => {
            let map = native_map_value(source);
            let mut id = map.first;
            while let Some(current) = id {
                let entry = native_map_entry(map, current);
                if visit(V::Tuple(Shared::new(vec![
                    entry.key.clone(),
                    entry.value.clone(),
                ])))
                .is_break()
                {
                    break;
                }
                id = entry.next;
            }
        }
        BuiltinCollectionKind::Set => {
            let V::Set(storage) = source else {
                panic!("Rust ABI: expected Set")
            };
            let map = storage.get();
            let mut id = map.first;
            while let Some(current) = id {
                let entry = native_map_entry(map, current);
                if visit(entry.key.clone()).is_break() {
                    break;
                }
                id = entry.next;
            }
        }
    }
}

fn native_builtin_reduce(kind: BuiltinCollectionKind, initial: V, step: V, source: V) -> V {
    let mut accumulator = initial;
    native_for_each_builtin(kind, &source, |value| {
        accumulator = step.apply(accumulator.clone()).apply(value);
        std::ops::ControlFlow::Continue(())
    });
    accumulator
}

fn native_array_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::Array,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn native_list_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::List,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn native_non_empty_list_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::NonEmptyList,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn native_range_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::Range,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn native_map_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::Map,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn native_set_reduce(_: &[V], initial: V) -> V {
    V::fun(vec![initial], |c, step| {
        V::fun(vec![c[0].clone(), step], |c, source| {
            native_builtin_reduce(
                BuiltinCollectionKind::Set,
                c[0].clone(),
                c[1].clone(),
                source,
            )
        })
    })
}

fn builtin_reducible_kind(dictionary: &V) -> Option<BuiltinCollectionKind> {
    let V::Dict(methods) = dictionary else {
        return None;
    };
    let Some(V::Fun(func)) = methods.get().get("reduce") else {
        return None;
    };
    if !func.get().captures.is_empty() {
        return None;
    }
    let code = func.get().code;
    if std::ptr::fn_addr_eq(code, native_array_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::Array)
    } else if std::ptr::fn_addr_eq(code, native_list_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::List)
    } else if std::ptr::fn_addr_eq(code, native_non_empty_list_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::NonEmptyList)
    } else if std::ptr::fn_addr_eq(code, native_range_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::Range)
    } else if std::ptr::fn_addr_eq(code, native_map_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::Map)
    } else if std::ptr::fn_addr_eq(code, native_set_reduce as fn(&[V], V) -> V) {
        Some(BuiltinCollectionKind::Set)
    } else {
        None
    }
}

// The selected Reducible controls order and representation. Standard native
// providers share the same persistent cursors as their Iterable counterparts.
pub fn native_prelude_reducible_dictionary(identity: &'static str) -> V {
    cached(identity, || {
        let (iterable, reduce): (&'static str, fn(&[V], V) -> V) = match identity {
            "std/array::Reducible" => ("std/array::Iterable", native_array_reduce),
            "std/list::Reducible" => ("std/list::Iterable", native_list_reduce),
            "std/non-empty-list::Reducible" => {
                ("std/non-empty-list::Iterable", native_non_empty_list_reduce)
            }
            "std/range::Reducible" => ("std/range::Iterable", native_range_reduce),
            "std/map::Reducible" => ("std/map::Iterable", native_map_reduce),
            "std/set::Reducible" => ("std/set::Iterable", native_set_reduce),
            _ => panic!("Rust ABI: unproven Reducible provider"),
        };
        V::dict(vec![
            (
                "iterate",
                native_iterable_dictionary(iterable).field("iterate"),
            ),
            ("reduce", V::fun(vec![], reduce)),
        ])
    })
}

pub fn native_prelude_pull(iterator: V) -> Option<(V, V)> {
    let pulled = native_iterator_operation("std/iterator::next", vec![iterator]);
    if pulled.tagged("std/prelude::Nothing") {
        return None;
    }
    assert!(
        pulled.tagged("std/prelude::Just"),
        "Rust ABI: Prelude iterator Maybe"
    );
    let V::Tuple(pair) = pulled.payload() else {
        panic!("Rust ABI: Prelude iterator pair")
    };
    let [value, rest] = pair.get().as_slice() else {
        panic!("Rust ABI: Prelude iterator pair arity")
    };
    Some((value.clone(), rest.clone()))
}

fn native_prelude_for_each_step(action: V, iterator: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![action, iterator], |c, _| {
            let Some((value, rest)) = native_prelude_pull(c[1].clone()) else {
                return V::leaf(vec![], |_, _| Ok(V::Unit));
            };
            V::bind(
                c[0].apply(value),
                V::fun(vec![c[0].clone(), rest], |c, _| {
                    native_prelude_for_each_step(c[0].clone(), c[1].clone())
                }),
            )
        })],
    )
}

pub fn native_prelude_collection(name: &str, dictionaries: Vec<V>, arguments: Vec<V>) -> V {
    match name {
        "std/prelude::sum" | "std/prelude::product" => {
            let [reducible, zero, add] = dictionaries.as_slice() else {
                panic!("Rust ABI: sum dictionaries")
            };
            let [source]: [V; 1] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: sum arity"));
            reducible
                .field("reduce")
                .apply(
                    zero.field(if name == "std/prelude::sum" {
                        "zero"
                    } else {
                        "one"
                    })
                    .apply(V::Unit),
                )
                .apply(add.field(if name == "std/prelude::sum" {
                    "add"
                } else {
                    "mul"
                }))
                .apply(source)
        }
        "std/prelude::reduce" => {
            let [reducible] = dictionaries.as_slice() else {
                panic!("Rust ABI: reduce dictionary")
            };
            let [initial, step, source]: [V; 3] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: reduce arity"));
            reducible
                .field("reduce")
                .apply(initial)
                .apply(step)
                .apply(source)
        }
        "std/prelude::combine" => {
            let [reducible, monoid] = dictionaries.as_slice() else {
                panic!("Rust ABI: combine dictionaries")
            };
            let [source]: [V; 1] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: combine arity"));
            reducible
                .field("reduce")
                .apply(monoid.field("empty").apply(V::Unit))
                .apply(monoid.field("append"))
                .apply(source)
        }
        "std/prelude::any" | "std/prelude::all" => {
            let [iterable] = dictionaries.as_slice() else {
                panic!("Rust ABI: any/all dictionary")
            };
            let [predicate, source]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: any/all arity"));
            let all = name == "std/prelude::all";
            if let Some(kind) = builtin_iterable_kind(iterable) {
                let mut result = all;
                native_for_each_builtin(kind, &source, |value| {
                    let accepted = predicate.apply(value).boolean();
                    if accepted != all {
                        result = accepted;
                        std::ops::ControlFlow::Break(())
                    } else {
                        std::ops::ControlFlow::Continue(())
                    }
                });
                return V::Bool(result);
            }
            let mut iterator = iterable.field("iterate").apply(source);
            while let Some((value, rest)) = native_prelude_pull(iterator) {
                let accepted = predicate.apply(value).boolean();
                if accepted != all {
                    return V::Bool(accepted);
                }
                iterator = rest;
            }
            V::Bool(all)
        }
        "std/prelude::join" => {
            let [reducible] = dictionaries.as_slice() else {
                panic!("Rust ABI: join dictionary")
            };
            let [separator, source]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: join arity"));
            if let Some(kind) = builtin_reducible_kind(reducible) {
                let sep = native_text(&separator);
                if matches!(kind, BuiltinCollectionKind::Array) {
                    let V::Array(values) = &source else {
                        panic!("Rust ABI: Iterable Array")
                    };
                    let items = values.get();
                    if items.is_empty() {
                        return V::text("");
                    }
                    let mut total = sep.len().saturating_mul(items.len() - 1);
                    for item in items {
                        total = total.saturating_add(native_text(item).len());
                    }
                    let mut out = String::with_capacity(total);
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            out.push_str(sep);
                        }
                        out.push_str(native_text(item));
                    }
                    return V::Text(Shared::new(out));
                }
                let mut out = String::new();
                let mut first = true;
                native_for_each_builtin(kind, &source, |value| {
                    let text = native_text(&value);
                    if !first {
                        out.push_str(sep);
                    }
                    first = false;
                    out.push_str(text);
                    std::ops::ControlFlow::Continue(())
                });
                return V::Text(Shared::new(out));
            }
            // Persistent pieces keep each reduction step constant-time, even
            // when a provider retains or reuses an earlier accumulator.
            let step = V::fun(vec![], |_, state| {
                V::fun(vec![state], |c, value| {
                    native_text(&value);
                    V::list_cons(value, c[0].clone())
                })
            });
            let result = reducible
                .field("reduce")
                .apply(V::ListEmpty)
                .apply(step)
                .apply(source);
            // Only walk the accumulator here; the selected reduce remains
            // the sole traversal of the source collection.
            let mut pieces = Vec::new();
            let mut remaining = &result;
            while let Some(cell) = remaining.list_cell() {
                pieces.push(native_text(&cell.head));
                remaining = &cell.tail;
            }
            pieces.reverse();
            V::Text(Shared::new(pieces.join(native_text(&separator))))
        }
        "std/prelude::forEach" => {
            let [iterable] = dictionaries.as_slice() else {
                panic!("Rust ABI: forEach dictionary")
            };
            let [action, source]: [V; 2] = arguments
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: forEach arity"));
            V::effect(
                Instruction::Defer,
                vec![V::fun(vec![iterable.clone(), action, source], |c, _| {
                    native_prelude_for_each_step(
                        c[1].clone(),
                        c[0].field("iterate").apply(c[2].clone()),
                    )
                })],
            )
        }
        _ => panic!("Rust ABI: unproven Prelude collection operation"),
    }
}

#[cfg(test)]
mod prelude_collection_tests {
    use super::*;

    fn integer_operation(multiply: bool) -> V {
        V::fun(vec![V::Bool(multiply)], |c, left| {
            V::fun(vec![c[0].clone(), left], |c, right| {
                binary(if c[0].boolean() { "*" } else { "+" }, c[1].clone(), right)
            })
        })
    }

    #[test]
    fn reduce_large_range_bounds_live_values_and_effect_frames() {
        enable_cycle_collection();
        let step = V::fun(vec![], |_, accumulator| {
            assert!(LIVE.with(Cell::get) < 100, "retained reduction cursors");
            V::fun(vec![accumulator], |c, value| {
                binary("+", c[0].clone(), value)
            })
        });
        let plan = V::leaf(vec![step], |c, _| {
            Ok(native_prelude_collection(
                "std/prelude::reduce",
                vec![native_prelude_reducible_dictionary("std/range::Reducible")],
                vec![
                    V::Int(0),
                    c[0].clone(),
                    native_range(V::Int(0), V::Int(100_000), false),
                ],
            ))
        });
        let mut context = NativeContext::default();
        let result = context
            .root(plan)
            .unwrap_or_else(|_| panic!("reduce failed"));
        assert_eq!(result.render(), "4999950000");
        let baseline = NativeMachine::new(
            NativeContext::default(),
            V::leaf(vec![], |_, _| Ok(V::Unit)),
        );
        assert_eq!(context.peak_frames, baseline.stack.len());
        drop(baseline);
        drop(result);
        let empty = native_prelude_collection(
            "std/prelude::reduce",
            vec![native_prelude_reducible_dictionary("std/range::Reducible")],
            vec![
                V::Int(9),
                integer_operation(false),
                native_range(V::Int(0), V::Int(0), false),
            ],
        );
        assert_eq!(empty.render(), "9");
        drop(empty);
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn product_and_combine_use_selected_identity_and_step_including_empty_input() {
        enable_cycle_collection();
        for name in ["std/prelude::product", "std/prelude::combine"] {
            for empty in [false, true] {
                let identity = V::fun(vec![], |_, _| V::Int(7));
                let append = V::fun(vec![], |_, left| {
                    V::fun(vec![left], |c, right| {
                        binary("+", binary("*", c[0].clone(), V::Int(10)), right)
                    })
                });
                let reducible = native_prelude_reducible_dictionary("std/range::Reducible");
                let dictionaries = if name == "std/prelude::product" {
                    vec![
                        reducible,
                        V::dict(vec![("one", identity)]),
                        V::dict(vec![("mul", append)]),
                    ]
                } else {
                    vec![
                        reducible,
                        V::dict(vec![("empty", identity), ("append", append)]),
                    ]
                };
                let result = native_prelude_collection(
                    name,
                    dictionaries,
                    vec![native_range(
                        V::Int(1),
                        V::Int(if empty { 1 } else { 4 }),
                        false,
                    )],
                );
                assert_eq!(result.render(), if empty { "7" } else { "7123" });
                drop(result);
            }
        }
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn any_and_all_stop_source_pulls_and_predicates_at_the_deciding_element() {
        enable_cycle_collection();
        for all in [false, true] {
            let calls = V::reference(V::Int(0));
            let iterator = native_iterator_unfold(
                V::fun(vec![calls.clone()], |c, state| {
                    assert_eq!(state.render(), "0", "pulled beyond deciding element");
                    c[0].write_reference(binary("+", c[0].read_reference(), V::Int(1)));
                    V::adt(
                        "std/prelude::Just",
                        V::Tuple(Shared::new(vec![V::Int(42), V::Int(1)])),
                    )
                }),
                V::Int(0),
            );
            assert_eq!(calls.read_reference().render(), "0");
            let predicate = V::fun(vec![V::Bool(!all), calls.clone()], |c, value| {
                assert_eq!(value.render(), "42");
                c[1].write_reference(binary("+", c[1].read_reference(), V::Int(10)));
                c[0].clone()
            });
            let name = if all {
                "std/prelude::all"
            } else {
                "std/prelude::any"
            };
            let result = native_prelude_collection(
                name,
                vec![native_iterable_dictionary("std/iterator::Iterable")],
                vec![predicate, iterator],
            );
            assert_eq!(result.boolean(), !all);
            assert_eq!(calls.read_reference().render(), "11");
            drop((result, calls));
            let empty = native_prelude_collection(
                name,
                vec![native_iterable_dictionary("std/range::Iterable")],
                vec![
                    V::fun(vec![], |_, _| panic!("empty predicate")),
                    native_range(V::Int(0), V::Int(0), false),
                ],
            );
            assert_eq!(empty.boolean(), all);
            drop(empty);
        }
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn join_large_collection_uses_selected_reduce_order_and_releases_pieces() {
        enable_cycle_collection();
        let calls = V::reference(V::Int(0));
        // This provider exposes only reduce and chooses reverse source order.
        let reducible = V::dict(vec![(
            "reduce",
            V::fun(vec![calls.clone()], |c, initial| {
                c[0].write_reference(binary("+", c[0].read_reference(), V::Int(1)));
                V::fun(vec![initial], |c, step| {
                    V::fun(vec![c[0].clone(), step], |c, source| {
                        let V::Array(values) = source else { panic!() };
                        values
                            .get()
                            .iter()
                            .rev()
                            .fold(c[0].clone(), |state, value| {
                                c[1].apply(state).apply(value.clone())
                            })
                    })
                })
            }),
        )]);
        let mut values = vec![V::text("x"); 100_000];
        values[0] = V::text("a");
        values[99_999] = V::text("z");
        let output = native_prelude_collection(
            "std/prelude::join",
            vec![reducible.clone()],
            vec![V::text(","), V::Array(Shared::new(values))],
        );
        assert_eq!(native_text(&output).len(), 199_999);
        assert!(native_text(&output).starts_with("z,x,"));
        assert!(native_text(&output).ends_with(",x,a"));
        assert_eq!(calls.read_reference().render(), "1");
        let empty = native_prelude_collection(
            "std/prelude::join",
            vec![reducible],
            vec![V::text(","), V::Array(Shared::new(vec![]))],
        );
        assert_eq!(native_text(&empty), "");
        assert_eq!(calls.read_reference().render(), "2");
        drop((output, empty, calls));
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn for_each_is_cold_replays_and_never_pulls_after_failure_or_defect() {
        enable_cycle_collection();
        for defect in [false, true] {
            let log = V::reference(V::Int(0));
            let iterable = V::dict(vec![(
                "iterate",
                V::fun(vec![log.clone()], |c, _| {
                    c[0].write_reference(binary("+", c[0].read_reference(), V::Int(10)));
                    native_iterator_unfold(
                        V::fun(vec![c[0].clone()], |c, state| {
                            assert_eq!(state.render(), "0", "must not pull after failed action");
                            c[0].write_reference(binary("+", c[0].read_reference(), V::Int(1)));
                            V::adt(
                                "std/prelude::Just",
                                V::Tuple(Shared::new(vec![state, V::Int(1)])),
                            )
                        }),
                        V::Int(0),
                    )
                }),
            )]);
            let action = V::fun(vec![V::Bool(defect)], |c, _| {
                V::leaf(vec![c[0].clone()], |c, _| {
                    if c[0].boolean() {
                        panic!("callback defect")
                    }
                    Err(NativeExit::failure(V::text("typed")))
                })
            });
            let plan = native_prelude_collection(
                "std/prelude::forEach",
                vec![iterable],
                vec![action, V::Unit],
            );
            assert_eq!(log.read_reference().render(), "0");
            for run in 1..=2 {
                let outcome = NativeContext {
                    gc_every: 1,
                    ..NativeContext::default()
                }
                .root(plan.clone());
                if defect {
                    assert!(matches!(outcome, Err(NativeExit::Defect(_))));
                } else {
                    assert!(
                        matches!(outcome, Err(NativeExit::Failure(value)) if value.render() == "typed")
                    );
                }
                assert_eq!(log.read_reference().render(), (run * 11).to_string());
            }
            drop((plan, log));
            clear_dictionaries();
            assert_eq!(collect_cycles().unwrap().reclaimed, 0);
            assert_eq!(LIVE.with(Cell::get), 0);
        }
    }

    #[test]
    fn for_each_large_iterator_bounds_frames_and_releases_cursors() {
        enable_cycle_collection();
        let iterator = native_iterator_unfold(
            V::fun(vec![], |_, state| {
                let V::Int(n) = state else { panic!() };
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
        let plan = native_prelude_collection(
            "std/prelude::forEach",
            vec![native_iterable_dictionary("std/iterator::Iterable")],
            vec![
                V::fun(vec![], |_, _| V::leaf(vec![], |_, _| Ok(V::Unit))),
                iterator,
            ],
        );
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert!(context.peak_frames <= 2, "{}", context.peak_frames);
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn builtin_reducible_and_iterable_fast_paths_cover_all_collections_and_respect_custom_overrides(
    ) {
        enable_cycle_collection();
        // Inclusive range up to MAX_INT boundary (must not overflow).
        let max_range = native_range(
            V::Int(9_007_199_254_740_990),
            V::Int(9_007_199_254_740_991),
            true,
        );
        let count_step = V::fun(vec![], |_, acc| {
            V::fun(vec![acc], |c, _| binary("+", c[0].clone(), V::Int(1)))
        });
        let count = native_prelude_collection(
            "std/prelude::reduce",
            vec![native_prelude_reducible_dictionary("std/range::Reducible")],
            vec![V::Int(0), count_step.clone(), max_range.clone()],
        );
        assert_eq!(count.render(), "2");
        assert!(native_prelude_collection(
            "std/prelude::any",
            vec![native_iterable_dictionary("std/range::Iterable")],
            vec![
                V::fun(vec![], |_, v| V::Bool(matches!(
                    v,
                    V::Int(9_007_199_254_740_991)
                ))),
                max_range,
            ],
        )
        .boolean());

        // Join on Array, List, NonEmptyList, and Set of Strings.
        let arr_strs = V::Array(Shared::new(vec![V::text("a"), V::text("b"), V::text("c")]));
        let list_strs = V::list_from_values(vec![V::text("a"), V::text("b"), V::text("c")]);
        let nel_strs = V::Record(Shared::new(BTreeMap::from([
            ("head".into(), V::text("a")),
            (
                "tail".into(),
                V::list_from_values(vec![V::text("b"), V::text("c")]),
            ),
        ])));
        for (dict_id, source) in [
            ("std/array::Reducible", arr_strs.clone()),
            ("std/list::Reducible", list_strs),
            ("std/non-empty-list::Reducible", nel_strs),
        ] {
            let joined = native_prelude_collection(
                "std/prelude::join",
                vec![native_prelude_reducible_dictionary(dict_id)],
                vec![V::text("-"), source],
            );
            assert_eq!(native_text(&joined), "a-b-c");
        }

        // Custom Reducible reusing std/array::Iterable.iterate must still call custom reduce.
        let custom_reducible = V::dict(vec![
            (
                "iterate",
                native_iterable_dictionary("std/array::Iterable").field("iterate"),
            ),
            (
                "reduce",
                V::fun(vec![], |_, init| {
                    V::fun(vec![init], |c, step| {
                        V::fun(vec![c[0].clone(), step], |c, _| {
                            c[1].apply(c[0].clone()).apply(V::text("override"))
                        })
                    })
                }),
            ),
        ]);
        let custom_joined = native_prelude_collection(
            "std/prelude::join",
            vec![custom_reducible],
            vec![V::text("-"), arr_strs],
        );
        assert_eq!(native_text(&custom_joined), "override");

        drop((count, count_step, custom_joined));
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
