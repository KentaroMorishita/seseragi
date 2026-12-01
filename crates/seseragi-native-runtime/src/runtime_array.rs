pub fn native_array_index(values: V, offset: V) -> V {
    native_maybe(native_array_get(values, offset))
}

/// The element at an Array index, without building the `Maybe` around it.
/// A match on the index reads this directly.
#[inline]
pub fn native_array_get(values: V, offset: V) -> Option<V> {
    let (V::Array(values), V::Int(offset)) = (values, offset) else {
        panic!("Rust ABI: expected Array and Int")
    };
    // Clone the selected edge before dropping the container. Functions, Refs,
    // and cold Effects keep their existing managed capture/collector graph.
    usize::try_from(offset)
        .ok()
        .and_then(|index| values.get().get(index))
        .cloned()
}

pub fn native_maybe(value: Option<V>) -> V {
    match value {
        Some(value) => V::adt("std/prelude::Just", value),
        None => V::adt("std/prelude::Nothing", V::Unit),
    }
}

// Maybe display uses the checked child dictionary, including user/generic
// methods. Nothing skips the child; Just invokes it once at the shared depth.
pub fn native_maybe_display_dictionary(element: V, debug: bool) -> V {
    let method = if debug { "debug" } else { "show" };
    let captures = vec![element.field(method), native_display_grouping(&element)];
    let render = V::fun(captures, |capture, value| {
        native_display(|| {
            let V::Adt(value) = value else {
                panic!("Rust ABI: expected Maybe")
            };
            match value.get().0 {
                "std/prelude::Nothing" => V::text("Nothing"),
                "std/prelude::Just" => {
                    let text = native_payload_text(&capture[0], &capture[1], value.get().1.clone());
                    V::string(format!("Just {text}"))
                }
                _ => panic!("Rust ABI: expected canonical Maybe constructor"),
            }
        })
    });
    V::dict(vec![
        (method, render),
        ("grouped", native_grouped_variant()),
    ])
}

fn write_array_display(capture: &[V], value: &V, output: &mut String) {
    let V::Array(elements) = value else {
        panic!("Rust ABI: expected Array")
    };
    output.push('[');
    for (index, element) in elements.get().iter().enumerate() {
        if index != 0 {
            output.push_str(", ");
        }
        native_display_append(&capture[0], element, output);
    }
    output.push(']');
}

fn native_array_display_fn(capture: &[V], value: V) -> V {
    if !native_display_within_bound() {
        return V::text("…");
    }
    let capacity = match &value {
        V::Array(elements) => elements.get().len().saturating_mul(4).saturating_add(2),
        _ => 2,
    };
    let mut output = String::with_capacity(capacity);
    native_display_into(&mut output, |out| write_array_display(capture, &value, out));
    V::string(output)
}

// The selected element method is an explicit managed capture. Traversing an
// immutable Array holds no Ref, global, or collector borrow across user code.
pub fn native_array_display_dictionary(element: V, debug: bool) -> V {
    let method = if debug { "debug" } else { "show" };
    let render = V::fun(vec![element.field(method)], native_array_display_fn);
    V::dict(vec![(method, render)])
}

#[cfg(test)]
mod array_tests {
    use super::*;

    #[test]
    fn maybe_display_skips_nothing_uses_selected_methods_and_restores_depth() {
        enable_cycle_collection();
        for debug in [false, true] {
            let method = if debug { "debug" } else { "show" };
            let calls = V::reference(V::Int(0));
            let child = V::dict(vec![(
                method,
                V::fun(vec![calls.clone()], |capture, value| {
                    let V::Int(previous) = capture[0].read_reference() else {
                        panic!()
                    };
                    capture[0].write_reference(V::Int(previous + 1));
                    let V::Int(n) = value else { panic!() };
                    if n == 0 {
                        panic!("selected child defect")
                    }
                    V::text(&format!("selected:{n}"))
                }),
            )]);
            let dictionary = native_maybe_display_dictionary(child, debug);
            assert_eq!(
                dictionary
                    .field(method)
                    .apply(V::adt("std/prelude::Nothing", V::Unit))
                    .render(),
                "Nothing"
            );
            assert_eq!(calls.read_reference().render(), "0");
            assert_eq!(
                dictionary
                    .field(method)
                    .apply(V::adt("std/prelude::Just", V::Int(42)))
                    .render(),
                "Just selected:42"
            );
            assert_eq!(calls.read_reference().render(), "1");
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dictionary
                    .field(method)
                    .apply(V::adt("std/prelude::Just", V::Int(0)))
            }));
            assert!(failed.is_err());
            assert_eq!(calls.read_reference().render(), "2");
            assert_eq!(DISPLAY_DEPTH.with(Cell::get), 0);
            drop((dictionary, calls));
            collect_cycles().unwrap();
            assert_eq!(LIVE.with(Cell::get), 0);
        }
    }

    #[test]
    fn array_index_values_outlive_containers_and_keep_collector_edges() {
        enable_cycle_collection();
        let cell = V::reference(V::Int(41));
        let callback = V::fun(vec![cell.clone()], |captures, _| {
            captures[0].read_reference()
        });
        let values = V::Array(Shared::new(vec![callback.clone(), cell.clone()]));
        let selected = native_array_index(values.clone(), V::Int(0)).payload();
        let reference = native_array_index(values.clone(), V::Int(1)).payload();
        for offset in [i64::MIN, -1, 2, i64::MAX] {
            assert!(
                native_array_index(values.clone(), V::Int(offset)).tagged("std/prelude::Nothing")
            );
        }
        assert!(native_array_index(V::Array(Shared::new(vec![])), V::Int(0))
            .tagged("std/prelude::Nothing"));
        drop((values, callback));
        assert_eq!(selected.apply(V::Unit).render(), "41");
        reference.write_reference(V::Int(42));
        assert_eq!(selected.apply(V::Unit).render(), "42");
        // The selected edge roots a duplicate cyclic capture graph. Borrowing
        // the Ref must still defer collection; dropping all roots reclaims it.
        cell.write_reference(V::Array(Shared::new(vec![
            selected.clone(),
            selected.clone(),
        ])));
        let V::Reference(shared) = &reference else {
            panic!()
        };
        let borrowed = shared.get().borrow();
        assert!(collect_cycles().is_err());
        drop(borrowed);
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        drop((cell, reference, selected));
        assert!(collect_cycles().unwrap().reclaimed > 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn array_methods_stop_at_defects_restore_depth_and_release_captured_cycles() {
        enable_cycle_collection();
        let log = V::reference(V::Int(0));
        for debug in [false, true] {
            let method = if debug { "debug" } else { "show" };
            let child = V::dict(vec![(
                method,
                V::fun(vec![log.clone()], |capture, value| {
                    let V::Int(previous) = capture[0].read_reference() else {
                        panic!()
                    };
                    let V::Int(n) = value else { panic!() };
                    capture[0].write_reference(V::Int(previous * 10 + n));
                    if n == 2 {
                        panic!("second element defect")
                    }
                    V::text(&format!("selected:{n}"))
                }),
            )]);
            let dictionary = native_array_display_dictionary(child.clone(), debug);
            log.write_reference(V::Int(0));
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dictionary.field(method).apply(V::Array(Shared::new(vec![
                    V::Int(1),
                    V::Int(2),
                    V::Int(3),
                ])))
            }));
            assert!(failed.is_err());
            assert_eq!(log.read_reference().render(), "12");
            assert_eq!(DISPLAY_DEPTH.with(Cell::get), 0);
            log.write_reference(V::Int(0));
            assert_eq!(
                dictionary
                    .field(method)
                    .apply(V::Array(Shared::new(vec![])))
                    .render(),
                "[]"
            );
            assert_eq!(log.read_reference().render(), "0");
            assert_eq!(
                dictionary
                    .field(method)
                    .apply(V::Array(Shared::new(vec![V::Int(3), V::Int(4)])))
                    .render(),
                "[selected:3, selected:4]"
            );
            assert_eq!(log.read_reference().render(), "34");
            // A rooted dictionary retains this Ref even when it points back to
            // duplicate copies of the dictionary and its selected method.
            log.write_reference(V::Array(Shared::new(vec![
                dictionary.clone(),
                dictionary.clone(),
                child.clone(),
            ])));
            assert_eq!(collect_cycles().unwrap().reclaimed, 0);
            log.write_reference(V::Int(0));
            drop((dictionary, child));
        }
        drop(log);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);

        let cell = V::reference(V::Unit);
        let child = V::dict(vec![(
            "show",
            V::fun(vec![cell.clone()], |capture, _| capture[0].read_reference()),
        )]);
        let dictionary = native_array_display_dictionary(child, false);
        cell.write_reference(dictionary.clone());
        let V::Reference(reference) = &cell else {
            panic!()
        };
        let guard = reference.get().borrow();
        assert!(collect_cycles().is_err());
        drop(guard);
        drop((cell, dictionary));
        assert!(collect_cycles().unwrap().reclaimed > 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn array_tuple_and_list_display_share_the_depth_bound() {
        fn expected(remaining: usize, depth: usize) -> String {
            if depth >= 128 {
                return "…".into();
            }
            if remaining == 0 {
                return "1".into();
            }
            let child = expected(remaining - 1, depth + 1);
            match remaining % 3 {
                0 => format!("[{child}]"),
                1 => format!("`[{child}]"),
                _ => format!("({child}, {})", if depth + 1 >= 128 { "…" } else { "0" }),
            }
        }
        for debug in [false, true] {
            let primitive = native_primitive_display_dictionary(if debug {
                "Debug<std/prelude::Int>"
            } else {
                "Show<std/prelude::Int>"
            });
            let mut value = V::Int(1);
            let mut dictionary = primitive.clone();
            for depth in 1..=130 {
                match depth % 3 {
                    0 => {
                        value = V::Array(Shared::new(vec![value]));
                        dictionary = native_array_display_dictionary(dictionary, debug);
                    }
                    1 => {
                        value = V::list_cons(value, V::ListEmpty);
                        dictionary = native_list_display_dictionary(dictionary, debug);
                    }
                    _ => {
                        value = V::Tuple(Shared::new(vec![value, V::Int(0)]));
                        dictionary = native_tuple_display_dictionary(
                            vec![dictionary, primitive.clone()],
                            debug,
                        );
                    }
                }
            }
            let output = dictionary
                .field(if debug { "debug" } else { "show" })
                .apply(value);
            assert_eq!(output.render(), expected(130, 0));
            assert_eq!(DISPLAY_DEPTH.with(Cell::get), 0);
            drop((primitive, dictionary, output));
            assert_eq!(LIVE.with(Cell::get), 0);
        }
    }

    #[test]
    fn deeply_nested_array_dictionary_captures_drop_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut dictionary = native_primitive_display_dictionary("Show<std/prelude::Int>");
                let mut value = V::Int(1);
                for _ in 0..100_000 {
                    dictionary = native_array_display_dictionary(dictionary, false);
                    value = V::Array(Shared::new(vec![value]));
                }
                // Display itself is bounded; destroy the much deeper value and
                // method-capture graphs through the existing iterative drop queue.
                drop((dictionary, value));
                assert_eq!(LIVE.with(Cell::get), 0);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn direct_buffer_display_avoids_per_element_managed_text_allocations() {
        let int_show = native_primitive_display_dictionary("Show<std/prelude::Int>");
        let int_debug = native_primitive_display_dictionary("Debug<std/prelude::Int>");
        let string_debug = native_primitive_display_dictionary("Debug<std/prelude::String>");
        let string_show = native_primitive_display_dictionary("Show<std/prelude::String>");
        let array_int = native_array_display_dictionary(int_show.clone(), false).field("show");
        let tuple_mixed =
            native_tuple_display_dictionary(vec![int_debug.clone(), string_debug.clone()], true)
                .field("debug");
        let list_int = native_list_display_dictionary(int_show.clone(), false).field("show");
        let nested_array = native_array_display_dictionary(
            native_tuple_display_dictionary(vec![int_debug.clone(), string_debug.clone()], true),
            true,
        )
        .field("debug");

        let array_val = V::Array(Shared::new(vec![
            V::Int(1),
            V::Int(2),
            V::Int(3),
            V::Int(4),
        ]));
        let before = ALLOCATIONS.with(Cell::get);
        let rendered = array_int.apply(array_val);
        assert_eq!(ALLOCATIONS.with(Cell::get) - before, 1);
        assert_eq!(rendered.render(), "[1, 2, 3, 4]");
        drop(rendered);

        let tuple_val = V::Tuple(Shared::new(vec![V::Int(-7), V::text("a\n\"b\"")]));
        let before = ALLOCATIONS.with(Cell::get);
        let rendered = tuple_mixed.apply(tuple_val);
        assert_eq!(ALLOCATIONS.with(Cell::get) - before, 1);
        assert_eq!(rendered.render(), "(-7, \"a\\n\\\"b\\\"\")");
        drop(rendered);

        let list_val = V::list_from_values(vec![V::Int(10), V::Int(20), V::Int(30)]);
        let before = ALLOCATIONS.with(Cell::get);
        let rendered = list_int.apply(list_val);
        assert_eq!(ALLOCATIONS.with(Cell::get) - before, 1);
        assert_eq!(rendered.render(), "`[10, 20, 30]");
        drop(rendered);

        let nested_val = V::Array(Shared::new(vec![
            V::Tuple(Shared::new(vec![V::Int(1), V::text("x")])),
            V::Tuple(Shared::new(vec![V::Int(2), V::text("y")])),
        ]));
        let before = ALLOCATIONS.with(Cell::get);
        let rendered = nested_array.apply(nested_val);
        assert_eq!(ALLOCATIONS.with(Cell::get) - before, 1);
        assert_eq!(rendered.render(), "[(1, \"x\"), (2, \"y\")]");
        drop(rendered);

        let text_val = V::text("plain");
        let string_show_fn = string_show.field("show");
        let before = ALLOCATIONS.with(Cell::get);
        let rendered = string_show_fn.apply(text_val);
        assert_eq!(ALLOCATIONS.with(Cell::get) - before, 0);
        assert_eq!(rendered.render(), "plain");
        drop(rendered);

        drop((
            int_show,
            int_debug,
            string_debug,
            string_show,
            string_show_fn,
            array_int,
            tuple_mixed,
            list_int,
            nested_array,
        ));
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
