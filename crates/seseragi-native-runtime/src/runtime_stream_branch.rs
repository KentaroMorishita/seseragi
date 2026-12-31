// `zip`, `merge` and `buffer` pull each source in its own branch Fiber, as
// the TypeScript runtime pulls each branch in its own execution. A branch
// opens its source, then pulls once per demand and sends every outcome to a
// results Queue. Resources acquired while pulling belong to the branch and
// are released when the branch closes. The branch's last finalizer reports
// how it ended, after its cursor has closed, so a Defect never strands the
// consumer. Messages are `(side, outcome, token)` tuples.
const BRANCH_OPENED: &str = "\0stream.branch.opened";
const BRANCH_ITEM: &str = "\0stream.branch.item";
const BRANCH_DONE: &str = "\0stream.branch.done";
const BRANCH_FAIL: &str = "\0stream.branch.fail";
const BRANCH_ENDED: &str = "\0stream.branch.ended";

fn branch_succeed(value: V) -> V {
    native_operation("effect.succeed", vec![value])
}
fn branch_then(first: V, next: V) -> V {
    V::bind(first, V::fun(vec![next], |c, _| c[0].clone()))
}
fn branch_message(side: &V, outcome: V, token: V) -> V {
    V::Tuple(Shared::new(vec![side.clone(), outcome, token]))
}
fn branch_offer(results: &V, side: &V, outcome: V, token: V) -> V {
    native_operation(
        "std/queue::offer",
        vec![branch_message(side, outcome, token), results.clone()],
    )
}
// Runs `cleanup` when `effect` ends with a failure, a Defect or cancellation.
fn branch_on_error(effect: V, cleanup: V) -> V {
    V::effect(
        Instruction::Bracket,
        vec![
            V::leaf(vec![], |_, _| Ok(stream_cell(V::Bool(false)))),
            V::fun(vec![effect], |c, finished| {
                V::bind(
                    c[0].clone(),
                    V::fun(vec![finished], |c, value| {
                        V::leaf(vec![c[0].clone(), value], |c, _| {
                            c[0].write_reference(V::Bool(true));
                            Ok(c[1].clone())
                        })
                    }),
                )
            }),
            V::fun(vec![cleanup], |c, finished| {
                if finished.read_reference().boolean() {
                    branch_succeed(V::Unit)
                } else {
                    c[0].clone()
                }
            }),
        ],
    )
}
// The branch Fiber. `demand` is the Effect that waits for the next pull; its
// result travels with an item as the token. `buffered` branches stop after
// the source ends or fails; other branches stay open until their consumer
// closes them.
fn branch_body(source: V, side: V, demand: V, results: V, buffered: bool, overflow: V) -> V {
    let outcome = stream_cell(V::Unit);
    let finish = V::fun(
        vec![
            results.clone(),
            side.clone(),
            outcome.clone(),
            V::Bool(buffered),
        ],
        |c, _| {
            let outcome = c[2].read_reference();
            let outcome = if matches!(outcome, V::Unit) {
                V::adt(BRANCH_ENDED, V::Unit)
            } else {
                outcome
            };
            let report = branch_report(&c[0], &c[1], outcome.clone(), &V::Unit, c[3].boolean());
            // A buffered failure or Defect discards the values that wait.
            if c[3].boolean() && !outcome.tagged(BRANCH_DONE) {
                branch_then(branch_drain(c[0].clone()), report)
            } else {
                report
            }
        },
    );
    let body = V::bind(
        V::effect(Instruction::Attempt, vec![stream_open(&source)]),
        V::fun(
            vec![
                side,
                demand,
                results.clone(),
                outcome,
                V::Bool(buffered),
                overflow,
            ],
            |c, opened| {
                if opened.tagged("std/prelude::Left") {
                    c[3].write_reference(V::adt(BRANCH_FAIL, opened.payload()));
                    return branch_succeed(V::Unit);
                }
                let cursor = opened.payload();
                let close = V::fun(vec![], |_, cursor| stream_close(&cursor));
                branch_then(
                    V::effect(
                        Instruction::AcquireRelease,
                        vec![branch_succeed(cursor.clone()), close],
                    ),
                    branch_then(
                        branch_report(
                            &c[2],
                            &c[0],
                            V::adt(BRANCH_OPENED, V::Unit),
                            &V::Unit,
                            false,
                        ),
                        branch_loop(
                            cursor,
                            c[0].clone(),
                            c[1].clone(),
                            c[2].clone(),
                            c[3].clone(),
                            c[4].clone(),
                            c[5].clone(),
                        ),
                    ),
                )
            },
        ),
    );
    // A buffered branch closes its source in an inner scope. When that scope
    // ends with a failure, a Defect or cancellation, including a Defect from
    // the source's cleanup after a normal end, the waiting values are
    // discarded, as TypeScript clears them when closing the source throws.
    let body = if buffered {
        branch_on_error(
            V::effect(Instruction::Scoped, vec![body]),
            branch_drain(results),
        )
    } else {
        body
    };
    V::effect(
        Instruction::Scoped,
        vec![branch_then(
            V::effect(
                Instruction::AcquireRelease,
                vec![branch_succeed(V::Unit), finish],
            ),
            body,
        )],
    )
}
fn branch_drain(results: V) -> V {
    V::bind(
        native_operation("std/queue::tryTake", vec![results.clone()]),
        V::fun(vec![results], |c, taken| {
            if taken.tagged("std/prelude::Right") && taken.payload().tagged("std/prelude::Just") {
                branch_drain(c[0].clone())
            } else {
                branch_succeed(V::Unit)
            }
        }),
    )
}
// `overflow` is Unit, or `(mode, capacity)` for a buffer that does not wait
// for space: mode 1 drops the oldest waiting value, 2 drops the new one and 3
// fails with `Right (BufferOverflow capacity)`.
fn branch_loop(
    cursor: V,
    side: V,
    demand: V,
    results: V,
    outcome: V,
    buffered: V,
    overflow: V,
) -> V {
    V::bind(
        demand.clone(),
        V::fun(
            vec![cursor, side, demand, results, outcome, buffered, overflow],
            |c, token| {
                // A buffered failure or Defect discards the waiting values as
                // soon as the pull ends, before the branch's cleanup runs.
                let pull = if c[5].boolean() {
                    branch_on_error(stream_pull(&c[0]), branch_drain(c[3].clone()))
                } else {
                    stream_pull(&c[0])
                };
                let mut captures = c.to_vec();
                captures.push(token);
                V::bind(
                    V::effect(Instruction::Attempt, vec![pull]),
                    V::fun(captures, |c, pulled| {
                        let buffered = c[5].boolean();
                        let outcome = if pulled.tagged("std/prelude::Left") {
                            V::adt(BRANCH_FAIL, pulled.payload())
                        } else if pulled.payload().tagged("std/prelude::Nothing") {
                            V::adt(BRANCH_DONE, V::Unit)
                        } else {
                            V::adt(BRANCH_ITEM, pulled.payload().payload())
                        };
                        if buffered && !outcome.tagged(BRANCH_ITEM) {
                            c[4].write_reference(outcome);
                            return branch_succeed(V::Unit);
                        }
                        let next = branch_loop(
                            c[0].clone(),
                            c[1].clone(),
                            c[2].clone(),
                            c[3].clone(),
                            c[4].clone(),
                            c[5].clone(),
                            c[6].clone(),
                        );
                        if matches!(c[6], V::Unit) {
                            return branch_then(
                                branch_report(&c[3], &c[1], outcome, &c[7], buffered),
                                next,
                            );
                        }
                        branch_offer_bounded(&c[3], &c[1], outcome, &c[4], &c[6], next)
                    }),
                )
            },
        ),
    )
}
// Enters `turn`, unless it is Unit, and returns the caller's turn.
fn branch_turn(turn: V) -> V {
    V::effect(
        Instruction::Concurrent(ConcurrentOperation::Turn),
        vec![turn],
    )
}
// Takes what the `senders` send, without a checkpoint. The caller stays in its
// turn, and enters the one that a message arrived in when it uses it.
fn branch_take(queue: V, senders: Vec<V>) -> V {
    V::effect(
        Instruction::Concurrent(ConcurrentOperation::QueueTakeOwned),
        vec![queue, V::Array(Shared::new(senders))],
    )
}
// Takes the next demand, which carries the consumer's turn, and enters that
// turn. The branch pulls as part of the consumer's work.
fn branch_take_demand(demands: V) -> V {
    V::bind(
        branch_take(demands, vec![]),
        V::fun(vec![], |_, asked| {
            branch_then(branch_turn(asked), branch_succeed(V::Unit))
        }),
    )
}
// Sends an outcome with the turn it arrived in. A buffered one carries the
// token of its demand instead.
fn branch_report(results: &V, side: &V, outcome: V, token: &V, buffered: bool) -> V {
    if buffered {
        return branch_offer(results, side, outcome, token.clone());
    }
    V::bind(
        branch_turn(V::Unit),
        V::fun(
            vec![results.clone(), side.clone(), outcome],
            |c, arrived| branch_offer(&c[0], &c[1], c[2].clone(), arrived),
        ),
    )
}
fn turn_number(turn: &V) -> i64 {
    let V::Int(turn) = turn else {
        panic!("Rust ABI: stream branch turn")
    };
    *turn
}
// Offers an item to a buffer that does not wait for space. The space check,
// the drop and the store are one scheduler operation, so the consumer
// cannot take a value between them.
fn branch_offer_bounded(results: &V, side: &V, item: V, outcome: &V, overflow: &V, next: V) -> V {
    let offer = V::effect(
        Instruction::Concurrent(ConcurrentOperation::QueueOfferBounded),
        vec![
            branch_message(side, item, V::Unit),
            results.clone(),
            overflow.index(0),
            overflow.index(1),
        ],
    );
    V::bind(
        offer,
        V::fun(
            vec![results.clone(), outcome.clone(), overflow.clone(), next],
            |c, full| {
                let (V::Int(mode), V::Int(capacity)) = (c[2].index(0), c[2].index(1)) else {
                    panic!("Rust ABI: stream buffer overflow")
                };
                if !full.boolean() || mode != 3 {
                    return c[3].clone();
                }
                // The offer has already discarded the waiting values, before
                // the source closes, as TypeScript clears them first.
                c[1].write_reference(V::adt(
                    BRANCH_FAIL,
                    native_right(V::adt("std/stream::BufferOverflow", V::Int(capacity))),
                ));
                branch_succeed(V::Unit)
            },
        ),
    )
}
// A branch handle: [Fiber, demand Queue, state]. State 0 is open; 1 means
// closed or ended, so closing it again does nothing.
fn branch_handle(fiber: V, demands: V) -> V {
    V::Tuple(Shared::new(vec![fiber, demands, stream_cell(V::Int(0))]))
}
fn branch_close(branch: &V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![branch.clone()], |c, _| {
            let state = c[0].index(2);
            if matches!(state.read_reference(), V::Int(1)) {
                return branch_succeed(V::Unit);
            }
            state.write_reference(V::Int(1));
            native_operation("std/effect::interrupt", vec![c[0].index(0)])
        })],
    )
}
// Interprets one branch outcome as a pull result: Just a value, Nothing at
// the end, the typed failure, or the Defect that ended the branch.
fn branch_result(branch: &V, outcome: V) -> V {
    if outcome.tagged(BRANCH_ITEM) {
        return branch_succeed(stream_item(outcome.payload()));
    }
    if outcome.tagged(BRANCH_DONE) {
        return branch_succeed(stream_done());
    }
    if outcome.tagged(BRANCH_FAIL) {
        return native_operation("effect.fail", vec![outcome.payload()]);
    }
    assert!(
        outcome.tagged(BRANCH_ENDED),
        "Rust ABI: stream branch outcome"
    );
    branch.index(2).write_reference(V::Int(1));
    V::bind(
        native_operation("std/effect::join", vec![branch.index(0)]),
        V::fun(vec![], |_, _| branch_succeed(stream_done())),
    )
}
// Forks a branch and waits until it has opened its source. An open failure
// or Defect is raised here, after the branch has ended.
fn branch_open(source: V, side: i64, results: V, demand: Option<V>, overflow: V) -> V {
    V::bind(
        native_operation("std/queue::unbounded", vec![V::Unit]),
        V::fun(
            vec![
                source,
                V::Int(side),
                results,
                demand.unwrap_or(V::Unit),
                overflow,
            ],
            |c, demands| {
                let buffered = !matches!(c[3], V::Unit);
                let demand = if buffered {
                    c[3].clone()
                } else {
                    branch_take_demand(demands.clone())
                };
                let body = branch_body(
                    c[0].clone(),
                    c[1].clone(),
                    demand,
                    c[2].clone(),
                    buffered,
                    c[4].clone(),
                );
                V::bind(
                    native_operation("std/effect::fork", vec![body]),
                    V::fun(vec![c[2].clone(), demands], |c, fiber| {
                        let branch = branch_handle(fiber, c[1].clone());
                        V::bind(
                            branch_take(c[0].clone(), vec![branch.index(0)]),
                            V::fun(vec![branch], |c, message| {
                                let outcome = message.index(1);
                                if outcome.tagged(BRANCH_OPENED) {
                                    return branch_then(
                                        branch_turn(message.index(2)),
                                        branch_succeed(c[0].clone()),
                                    );
                                }
                                V::bind(
                                    branch_result(&c[0], outcome),
                                    V::fun(vec![], |_, _| {
                                        native_effect_die(V::text("stream branch ended early"))
                                    }),
                                )
                            }),
                        )
                    }),
                )
            },
        ),
    )
}
fn branch_demand(branch: &V, turn: V) -> V {
    native_operation("std/queue::offer", vec![turn, branch.index(1)])
}
// Asks a branch for its next outcome, in the caller's turn.
fn branch_ask(branch: &V) -> V {
    V::bind(
        branch_turn(V::Unit),
        V::fun(vec![branch.clone()], |c, turn| branch_demand(&c[0], turn)),
    )
}
fn branch_side(message: &V) -> usize {
    match message.index(0) {
        V::Int(side) => side as usize,
        _ => panic!("Rust ABI: stream branch side"),
    }
}
// Opens `left` and then `right` as branches that share one results Queue.
// `kind` 0 builds a zip cursor and 1 a merge cursor.
fn branch_open_pair(kind: i64, left: V, right: V) -> V {
    V::bind(
        native_operation("std/queue::unbounded", vec![V::Unit]),
        V::fun(vec![left, right, V::Int(kind)], |c, results| {
            V::bind(
                branch_open(c[0].clone(), 0, results.clone(), None, V::Unit),
                V::fun(vec![c[1].clone(), results, c[2].clone()], |c, left| {
                    V::bind(
                        branch_on_error(
                            branch_open(c[0].clone(), 1, c[1].clone(), None, V::Unit),
                            branch_close(&left),
                        ),
                        V::fun(vec![left, c[1].clone(), c[2].clone()], |c, right| {
                            let cursor = if matches!(c[2], V::Int(0)) {
                                native_stream_zip_cursor(c[0].clone(), right, c[1].clone())
                            } else {
                                native_stream_merge_cursor(c[0].clone(), right, c[1].clone())
                            };
                            branch_succeed(cursor)
                        }),
                    )
                }),
            )
        }),
    )
}
// Both branches start closing before either cleanup is awaited, as
// TypeScript closes them concurrently, so one side's finalizer may wait for
// the other's. The side that ends first is joined first, so the Defect that
// happened first is the primary one. Both joins are finalizers of one scope,
// so a Defect from each side is kept.
fn branch_close_pair(left: &V, right: &V) -> V {
    V::bind(
        native_operation("std/deferred::make", vec![V::Unit]),
        V::fun(vec![left.clone(), right.clone()], |c, first| {
            let close = |branch: &V, side: i64| {
                let report =
                    native_operation("std/deferred::succeed", vec![V::Int(side), first.clone()]);
                native_operation(
                    "std/effect::fork",
                    vec![native_operation(
                        "std/effect::ensuring",
                        vec![report, branch_close(branch)],
                    )],
                )
            };
            V::bind(
                close(&c[0], 0),
                V::fun(vec![close(&c[1], 1), first.clone()], |c, left| {
                    V::bind(
                        c[0].clone(),
                        V::fun(vec![left, c[1].clone()], |c, right| {
                            branch_join_pair(&c[0], &right, &c[1])
                        }),
                    )
                }),
            )
        }),
    )
}
// Joins two closing Fibers, the one whose side `first` holds before the other.
fn branch_join_pair(left: &V, right: &V, first: &V) -> V {
    let join = |other: bool| {
        let release = V::fun(
            vec![left.clone(), right.clone(), first.clone(), V::Bool(other)],
            |c, _| {
                V::bind(
                    V::effect(
                        Instruction::Concurrent(ConcurrentOperation::AwaitOwned),
                        vec![
                            c[2].clone(),
                            V::Array(Shared::new(vec![c[0].clone(), c[1].clone()])),
                        ],
                    ),
                    V::fun(c.to_vec(), |c, side| {
                        let left = matches!(side, V::Int(0)) != c[3].boolean();
                        let closing = c[usize::from(!left)].clone();
                        native_operation("std/effect::join", vec![closing])
                    }),
                )
            },
        );
        V::effect(
            Instruction::AcquireRelease,
            vec![branch_succeed(V::Unit), release],
        )
    };
    V::effect(
        Instruction::Scoped,
        vec![branch_then(join(true), join(false))],
    )
}
// The Fibers of both sides of a zip or merge state.
fn branch_fibers(state: &V) -> Vec<V> {
    vec![state.index(0).index(0), state.index(1).index(0)]
}
fn branch_arrived(slots: &V, side: usize) -> bool {
    !matches!(slots.index(side), V::Unit)
}
fn branch_outcome(slots: &V, side: usize) -> V {
    slots.index(side).index(0)
}
fn branch_failed(outcome: &V) -> bool {
    outcome.tagged(BRANCH_FAIL) || outcome.tagged(BRANCH_ENDED)
}
fn branch_store(slots: &V, message: V) {
    let slot = V::Tuple(Shared::new(vec![message.index(1), message.index(2)]));
    branch_set_slot(slots, branch_side(&message), slot);
}
// Moves every outcome that has already arrived into its side's slot.
fn branch_collect(results: V, slots: V) -> V {
    V::bind(
        native_operation("std/queue::tryTake", vec![results.clone()]),
        V::fun(vec![results, slots], |c, taken| {
            if !(taken.tagged("std/prelude::Right") && taken.payload().tagged("std/prelude::Just"))
            {
                return branch_succeed(V::Unit);
            }
            branch_store(&c[1], taken.payload().payload());
            branch_collect(c[0].clone(), c[1].clone())
        }),
    )
}
// Waits for the outcomes that the `asked` sides can still send in the turn
// `limit`, and collects them. At most one side has not answered.
fn branch_arrivals(state: &V, slots: V, limit: V, asked: [bool; 2]) -> V {
    let current = slots.read_reference();
    let collect = branch_collect(state.index(2), slots);
    match (0..2).find(|side| asked[*side] && !branch_arrived(&current, *side)) {
        None => collect,
        Some(side) => branch_then(
            V::effect(
                Instruction::Concurrent(ConcurrentOperation::ArrivesInTurn),
                vec![state.index(2), state.index(side).index(0), limit],
            ),
            collect,
        ),
    }
}
// Zip state: [left, right, results, closed, close, slots]. A slot holds the
// `(outcome, turn it arrived in)` that a side has sent for the current pull.
fn native_stream_zip_cursor(left: V, right: V, results: V) -> V {
    let closed = stream_cell(V::Bool(false));
    let close = V::fun(vec![left.clone(), right.clone(), closed.clone()], |c, _| {
        V::effect(
            Instruction::Defer,
            vec![V::fun(c.to_vec(), |c, _| {
                c[2].write_reference(V::Bool(true));
                branch_close_pair(&c[0], &c[1])
            })],
        )
    });
    let state = V::Tuple(Shared::new(vec![
        left,
        right,
        results,
        closed,
        close.clone(),
        stream_cell(V::Tuple(Shared::new(vec![V::Unit, V::Unit]))),
    ]));
    let pull = V::fun(vec![state], |c, _| {
        let state = &c[0];
        if state.index(3).read_reference().boolean() {
            return stream_pure(stream_done());
        }
        let step = branch_then(
            branch_ask(&state.index(0)),
            branch_then(
                branch_ask(&state.index(1)),
                native_stream_zip_wait(state.clone()),
            ),
        );
        branch_on_error(step, state.index(4).apply(V::Unit))
    });
    stream_cursor(pull, close)
}
// Waits for the next outcome of either side.
fn native_stream_zip_wait(state: V) -> V {
    V::bind(
        branch_take(state.index(2), branch_fibers(&state)),
        V::fun(vec![state], |c, message| {
            branch_store(&c[0].index(5), message);
            branch_then(
                branch_collect(c[0].index(2), c[0].index(5)),
                native_stream_zip_choose(c[0].clone()),
            )
        }),
    )
}
// The turn of the earliest outcome that ends the stream.
fn native_stream_zip_stop(slots: &V) -> Option<(usize, i64)> {
    (0..2)
        .filter(|side| {
            branch_arrived(slots, *side) && !branch_outcome(slots, *side).tagged(BRANCH_ITEM)
        })
        .map(|side| (side, turn_number(&slots.index(side).index(1))))
        .min_by_key(|(_, turn)| *turn)
}
// An end or a failure stops the stream, once the other side had the rest of
// that turn to stop too. A failure of that turn wins over an end, and the left
// one over the right one. Stopping closes both sides, which cancels a pull
// still pending on the other. Two values make a pair.
fn native_stream_zip_choose(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            let slots = state.index(5).read_reference();
            if let Some((_, turn)) = native_stream_zip_stop(&slots) {
                return branch_then(
                    branch_arrivals(state, state.index(5), V::Int(turn), [true, true]),
                    native_stream_zip_finish(state.clone()),
                );
            }
            if (0..2).all(|side| branch_arrived(&slots, side)) {
                state
                    .index(5)
                    .write_reference(V::Tuple(Shared::new(vec![V::Unit, V::Unit])));
                let pair = V::Tuple(Shared::new(vec![
                    branch_outcome(&slots, 0).payload(),
                    branch_outcome(&slots, 1).payload(),
                ]));
                return branch_then(
                    branch_turn(slots.index(0).index(1)),
                    branch_then(
                        branch_turn(slots.index(1).index(1)),
                        stream_pure(stream_item(pair)),
                    ),
                );
            }
            native_stream_zip_wait(state.clone())
        })],
    )
}
fn native_stream_zip_finish(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            let slots = state.index(5).read_reference();
            let (first, turn) = native_stream_zip_stop(&slots).expect("zip stop");
            let side = (0..2)
                .find(|side| {
                    branch_arrived(&slots, *side)
                        && branch_failed(&branch_outcome(&slots, *side))
                        && turn_number(&slots.index(*side).index(1)) <= turn
                })
                .unwrap_or(first);
            let finish = branch_then(state.index(4).apply(V::Unit), stream_pure(stream_done()));
            branch_then(
                branch_turn(slots.index(side).index(1)),
                branch_then(
                    branch_result(&state.index(side), branch_outcome(&slots, side)),
                    finish,
                ),
            )
        })],
    )
}
// Merge state: [left, right, results, closed, pending flags, done flags,
// close, slots]. A slot holds `(outcome, turn it arrived in)` until it is
// chosen.
fn native_stream_merge_cursor(left: V, right: V, results: V) -> V {
    let closed = stream_cell(V::Bool(false));
    let close = V::fun(vec![left.clone(), right.clone(), closed.clone()], |c, _| {
        V::effect(
            Instruction::Defer,
            vec![V::fun(c.to_vec(), |c, _| {
                c[2].write_reference(V::Bool(true));
                branch_close_pair(&c[0], &c[1])
            })],
        )
    });
    let pair = |value: V| V::Tuple(Shared::new(vec![value.clone(), value]));
    let state = V::Tuple(Shared::new(vec![
        left,
        right,
        results,
        closed,
        stream_cell(pair(V::Bool(false))),
        stream_cell(pair(V::Bool(false))),
        close.clone(),
        stream_cell(pair(V::Unit)),
    ]));
    let pull = V::fun(vec![state], |c, _| {
        if c[0].index(3).read_reference().boolean() {
            return stream_pure(stream_done());
        }
        let close = c[0].index(6).apply(V::Unit);
        branch_on_error(native_stream_merge_step(c[0].clone()), close)
    });
    stream_cursor(pull, close)
}
fn branch_flags(cell: &V) -> [bool; 2] {
    let flags = cell.read_reference();
    [flags.index(0).boolean(), flags.index(1).boolean()]
}
fn branch_set_slot(cell: &V, side: usize, value: V) {
    let current = cell.read_reference();
    let mut values = vec![current.index(0), current.index(1)];
    values[side] = value;
    cell.write_reference(V::Tuple(Shared::new(values)));
}
fn branch_set_flag(cell: &V, side: usize, value: bool) {
    branch_set_slot(cell, side, V::Bool(value));
}
fn branch_settle() -> V {
    V::effect(Instruction::Concurrent(ConcurrentOperation::Settle), vec![])
}
// Asks every branch that is neither finished nor already asked, and waits
// until one has answered.
fn native_stream_merge_step(state: V) -> V {
    V::bind(
        branch_turn(V::Unit),
        V::fun(vec![state], |c, turn| {
            let state = &c[0];
            let pending = state.index(4);
            let done = branch_flags(&state.index(5));
            let slots = state.index(7).read_reference();
            if done == [true, true] {
                return branch_then(state.index(6).apply(V::Unit), stream_pure(stream_done()));
            }
            let mut demands = Vec::new();
            for side in 0..2 {
                if !done[side] && !branch_flags(&pending)[side] {
                    branch_set_flag(&pending, side, true);
                    demands.push(branch_demand(&state.index(side), turn.clone()));
                }
            }
            let gather = if (0..2).any(|side| branch_arrived(&slots, side)) {
                native_stream_merge_gather(state.clone())
            } else {
                V::bind(
                    branch_take(state.index(2), branch_fibers(state)),
                    V::fun(vec![state.clone()], |c, message| {
                        branch_store(&c[0].index(7), message);
                        native_stream_merge_gather(c[0].clone())
                    }),
                )
            };
            demands
                .into_iter()
                .rev()
                .fold(gather, |next, demand| branch_then(demand, next))
        }),
    )
}
// Gives the other side the rest of the turn that the first outcome arrived in,
// or that the consumer is in by now.
fn native_stream_merge_gather(state: V) -> V {
    branch_then(
        branch_collect(state.index(2), state.index(7)),
        V::bind(
            branch_turn(V::Unit),
            V::fun(vec![state], |c, now| {
                let state = &c[0];
                let slots = state.index(7).read_reference();
                let first = (0..2)
                    .filter(|side| branch_arrived(&slots, *side))
                    .map(|side| turn_number(&slots.index(side).index(1)))
                    .min()
                    .expect("merge slot");
                let limit = V::Int(first.max(turn_number(&now)));
                branch_then(
                    branch_arrivals(state, state.index(7), limit, branch_flags(&state.index(4))),
                    native_stream_merge_choose(state.clone()),
                )
            }),
        ),
    )
}
// A failure that arrived wins over a value. Then the side that arrived in the
// earlier turn wins, and left within one turn.
fn native_stream_merge_choose(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            let slots = state.index(7).read_reference();
            let side = (0..2)
                .filter(|side| branch_arrived(&slots, *side))
                .min_by_key(|side| {
                    let slot = slots.index(*side);
                    (!branch_failed(&slot.index(0)), turn_number(&slot.index(1)))
                })
                .expect("merge slot");
            let slot = slots.index(side);
            branch_set_slot(&state.index(7), side, V::Unit);
            branch_set_flag(&state.index(4), side, false);
            V::bind(
                branch_then(
                    branch_turn(slot.index(1)),
                    branch_result(&state.index(side), slot.index(0)),
                ),
                V::fun(vec![state.clone(), V::Int(side as i64)], |c, value| {
                    if value.tagged("std/prelude::Just") {
                        return stream_pure(value);
                    }
                    let V::Int(side) = c[1] else { unreachable!() };
                    branch_set_flag(&c[0].index(5), side as usize, true);
                    native_stream_merge_step(c[0].clone())
                }),
            )
        })],
    )
}
// `buffer` pulls ahead of its consumer while fewer than `capacity` values wait.
// A branch failure discards the waiting values, as in TypeScript.
// State: [branch, results, closed, failed, finished, failure].
fn native_stream_buffer(capacity: V, source: V) -> V {
    V::fun(vec![capacity, source], |c, _| {
        let capacity = c[0].clone();
        V::bind(
            native_operation("std/semaphore::make", vec![capacity]),
            V::fun(vec![c[1].clone()], |c, space| {
                V::bind(
                    native_operation("std/queue::unbounded", vec![V::Unit]),
                    V::fun(vec![c[0].clone(), space], |c, results| {
                        let demand = native_operation("std/semaphore::acquire", vec![c[1].clone()]);
                        V::bind(
                            branch_open(c[0].clone(), 0, results.clone(), Some(demand), V::Unit),
                            V::fun(vec![results], |c, branch| {
                                stream_pure(native_stream_buffer_cursor(branch, c[0].clone()))
                            }),
                        )
                    }),
                )
            }),
        )
    })
}
// `bufferDropping` and `bufferFailing` never wait for space: a branch whose
// buffer is full yields before it pulls, so the consumer can run first. A
// value that still finds the buffer full is dropped, drops another or fails. `mode` is as in `branch_loop`.
fn native_stream_buffer_bounded(mode: i64, capacity: V, source: V) -> V {
    V::fun(vec![V::Int(mode), capacity, source], |c, _| {
        V::bind(
            native_operation("std/queue::unbounded", vec![V::Unit]),
            V::fun(c.to_vec(), |c, results| {
                let full = V::effect(
                    Instruction::Concurrent(ConcurrentOperation::QueueFull),
                    vec![results.clone(), c[1].clone()],
                );
                let demand = V::bind(
                    full,
                    V::fun(vec![], |_, full| {
                        if full.boolean() {
                            native_operation("std/effect::yieldNow", vec![V::Unit])
                        } else {
                            branch_succeed(V::Unit)
                        }
                    }),
                );
                let overflow = V::Tuple(Shared::new(vec![c[0].clone(), c[1].clone()]));
                V::bind(
                    branch_open(c[2].clone(), 0, results.clone(), Some(demand), overflow),
                    V::fun(vec![results], |c, branch| {
                        stream_pure(native_stream_buffer_cursor(branch, c[0].clone()))
                    }),
                )
            }),
        )
    })
}
fn native_stream_buffer_cursor(branch: V, results: V) -> V {
    let state = V::Tuple(Shared::new(vec![
        branch,
        results,
        stream_cell(V::Bool(false)),
        stream_cell(V::Unit),
    ]));
    let close = V::fun(vec![state.clone()], |c, _| {
        V::effect(
            Instruction::Defer,
            vec![V::fun(c.to_vec(), |c, _| {
                c[0].index(2).write_reference(V::Bool(true));
                branch_close(&c[0].index(0))
            })],
        )
    });
    let pull = V::fun(vec![state], |c, _| native_stream_buffer_pull(c[0].clone()));
    stream_cursor(pull, close)
}
// A buffered branch reports its end or failure from its last finalizer, so
// its Fiber is about to finish. Joining it first lets a Defect from the
// source's cleanup take precedence over the reported outcome.
fn branch_finished(branch: &V, outcome: V) -> V {
    if outcome.tagged(BRANCH_ENDED) {
        return branch_result(branch, outcome);
    }
    branch.index(2).write_reference(V::Int(1));
    V::bind(
        native_operation("std/effect::join", vec![branch.index(0)]),
        V::fun(vec![branch.clone(), outcome], |c, _| {
            branch_result(&c[0], c[1].clone())
        }),
    )
}
fn native_stream_buffer_pull(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            if state.index(2).read_reference().boolean() {
                return stream_pure(stream_done());
            }
            let ended = state.index(3).read_reference();
            if !matches!(ended, V::Unit) {
                return branch_finished(&state.index(0), ended);
            }
            V::bind(
                native_operation("std/queue::take", vec![state.index(1)]),
                V::fun(vec![state.clone()], |c, message| {
                    let outcome = message.index(1);
                    if outcome.tagged(BRANCH_ITEM) {
                        // Only a waiting buffer hands out permits.
                        let token = message.index(2);
                        if matches!(token, V::Unit) {
                            return branch_result(&c[0].index(0), outcome);
                        }
                        return branch_then(
                            native_operation("std/semaphore::release", vec![token]),
                            branch_result(&c[0].index(0), outcome),
                        );
                    }
                    // The end, a failure or a Defect is final; later pulls
                    // report it again without waiting.
                    c[0].index(3).write_reference(outcome.clone());
                    branch_finished(&c[0].index(0), outcome)
                }),
            )
        })],
    )
}

// `debounce` pulls its source in a branch. A timer Fiber reports to the same
// results Queue as the branch, as side 1 with its generation as the token,
// so one take waits for whichever comes first. A pull still running when the
// timer fires carries over to the next pull. A timer that an item overtook
// is interrupted, and its stale generation is ignored. A timer that ends
// with a Defect from the Clock reports too, and joining it raises the
// Defect.
// State: [branch, results, duration, waiting, ended, demanded, timer,
// generation, closed]. `waiting` is Unit or `Just value`; `timer` is Unit or
// the timer Fiber.
fn native_stream_debounce(duration: V, source: V) -> V {
    V::fun(vec![duration, source], |c, _| {
        V::bind(
            native_operation("std/queue::unbounded", vec![V::Unit]),
            V::fun(c.to_vec(), |c, results| {
                V::bind(
                    branch_open(c[1].clone(), 0, results.clone(), None, V::Unit),
                    V::fun(vec![c[0].clone(), results], |c, branch| {
                        let state = V::Tuple(Shared::new(vec![
                            branch,
                            c[1].clone(),
                            c[0].clone(),
                            stream_cell(V::Unit),
                            stream_cell(V::Bool(false)),
                            stream_cell(V::Bool(false)),
                            stream_cell(V::Unit),
                            stream_cell(V::Int(0)),
                            stream_cell(V::Bool(false)),
                        ]));
                        let close = V::fun(vec![state.clone()], |c, _| {
                            V::effect(
                                Instruction::Defer,
                                vec![V::fun(c.to_vec(), |c, _| {
                                    c[0].index(8).write_reference(V::Bool(true));
                                    branch_then(
                                        native_timer_stop(&c[0].index(6)),
                                        branch_close(&c[0].index(0)),
                                    )
                                })],
                            )
                        });
                        let pull = V::fun(vec![state], |c, _| {
                            native_stream_debounce_pull(c[0].clone())
                        });
                        stream_pure(stream_cursor(pull, close))
                    }),
                )
            }),
        )
    })
}
// A timer Fiber's plan: sleeps for `duration`, then reports `(1, Unit,
// token)` to `results`. It reports however it ends, so a consumer waiting on
// `results` also learns about a Clock Defect; joining the Fiber raises it.
fn native_timer(duration: V, results: V, token: V) -> V {
    let report = V::fun(vec![results, token], |c, _| {
        branch_offer(&c[0], &V::Int(1), V::Unit, c[1].clone())
    });
    V::effect(
        Instruction::Scoped,
        vec![branch_then(
            V::effect(
                Instruction::AcquireRelease,
                vec![branch_succeed(V::Unit), report],
            ),
            native_clock_operation("std/clock::sleep", vec![duration]),
        )],
    )
}
// Removes the timer in `cell`, which has reported, from the caller's scope,
// then joins it: a timer that ended with a Defect raises it here.
fn native_timer_finished(cell: &V) -> V {
    let timer = cell.read_reference();
    cell.write_reference(V::Unit);
    branch_then(
        V::effect(
            Instruction::Concurrent(ConcurrentOperation::Retire),
            vec![timer.clone()],
        ),
        native_operation("std/effect::join", vec![timer]),
    )
}
// Interrupts the timer Fiber in `cell`, if there is one, waits for it to
// end and removes it from the caller's scope. A timer that already ended
// is only removed. Without the removal, the scope would keep one entry per
// timer until the stream's consumer finishes.
fn native_timer_stop(cell: &V) -> V {
    let timer = cell.read_reference();
    cell.write_reference(V::Unit);
    if matches!(timer, V::Unit) {
        branch_succeed(V::Unit)
    } else {
        branch_then(
            native_operation("std/effect::interrupt", vec![timer.clone()]),
            V::effect(
                Instruction::Concurrent(ConcurrentOperation::Retire),
                vec![timer],
            ),
        )
    }
}
fn native_stream_debounce_pull(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            if state.index(8).read_reference().boolean() {
                return stream_pure(stream_done());
            }
            let waiting = state.index(3).read_reference();
            if state.index(4).read_reference().boolean() {
                state.index(3).write_reference(V::Unit);
                return stream_pure(if matches!(waiting, V::Unit) {
                    stream_done()
                } else {
                    waiting
                });
            }
            let mut steps = Vec::new();
            if !state.index(5).read_reference().boolean() {
                state.index(5).write_reference(V::Bool(true));
                steps.push(branch_ask(&state.index(0)));
            }
            if !matches!(waiting, V::Unit) && matches!(state.index(6).read_reference(), V::Unit) {
                let V::Int(generation) = state.index(7).read_reference() else {
                    unreachable!()
                };
                state.index(7).write_reference(V::Int(generation + 1));
                let timer = native_timer(state.index(2), state.index(1), V::Int(generation + 1));
                steps.push(V::bind(
                    native_operation("std/effect::fork", vec![timer]),
                    V::fun(vec![state.index(6)], |c, fiber| {
                        c[0].write_reference(fiber);
                        branch_succeed(V::Unit)
                    }),
                ));
            }
            let take = V::bind(
                native_operation("std/queue::take", vec![state.index(1)]),
                V::fun(vec![state.clone()], |c, message| {
                    native_stream_debounce_message(c[0].clone(), message)
                }),
            );
            steps
                .into_iter()
                .rev()
                .fold(take, |next, step| branch_then(step, next))
        })],
    )
}
fn native_stream_debounce_message(state: V, message: V) -> V {
    if branch_side(&message) == 1 {
        let current = state.index(7).read_reference();
        let fresh = matches!((message.index(2), current), (V::Int(a), V::Int(b)) if a == b);
        let waiting = state.index(3).read_reference();
        if fresh && !matches!(waiting, V::Unit) {
            state.index(3).write_reference(V::Unit);
            return branch_then(native_timer_finished(&state.index(6)), stream_pure(waiting));
        }
        return native_stream_debounce_pull(state);
    }
    state.index(5).write_reference(V::Bool(false));
    let outcome = message.index(1);
    let stop = native_timer_stop(&state.index(6));
    if outcome.tagged(BRANCH_ITEM) {
        state
            .index(3)
            .write_reference(stream_item(outcome.payload()));
        return branch_then(stop, native_stream_debounce_pull(state));
    }
    if outcome.tagged(BRANCH_DONE) {
        state.index(4).write_reference(V::Bool(true));
        return branch_then(stop, native_stream_debounce_pull(state));
    }
    // A failure or Defect ends the stream; the waiting value is dropped.
    state.index(3).write_reference(V::Unit);
    branch_then(stop, branch_result(&state.index(0), outcome))
}
// `throttleFirst` pulls its source in a branch, as `debounce` does. It
// passes a value on, then drops what it pulls until the window's timer
// reports on the same results Queue as side 1. A timer that ends with a
// Defect from the Clock fails the stream, even while a pull waits for the
// source. State: [branch, results, duration, timer, open, demanded, ended,
// closed]; `timer` is Unit or the window's timer Fiber.
fn native_stream_throttle_first(duration: V, source: V) -> V {
    V::fun(vec![duration, source], |c, _| {
        V::bind(
            native_operation("std/queue::unbounded", vec![V::Unit]),
            V::fun(c.to_vec(), |c, results| {
                V::bind(
                    branch_open(c[1].clone(), 0, results.clone(), None, V::Unit),
                    V::fun(vec![c[0].clone(), results], |c, branch| {
                        let state = V::Tuple(Shared::new(vec![
                            branch,
                            c[1].clone(),
                            c[0].clone(),
                            stream_cell(V::Unit),
                            stream_cell(V::Bool(true)),
                            stream_cell(V::Bool(false)),
                            stream_cell(V::Bool(false)),
                            stream_cell(V::Bool(false)),
                        ]));
                        let close = V::fun(vec![state.clone()], |c, _| {
                            V::effect(
                                Instruction::Defer,
                                vec![V::fun(c.to_vec(), |c, _| {
                                    c[0].index(7).write_reference(V::Bool(true));
                                    branch_then(
                                        native_timer_stop(&c[0].index(3)),
                                        branch_close(&c[0].index(0)),
                                    )
                                })],
                            )
                        });
                        let pull = V::fun(vec![state], |c, _| {
                            native_stream_throttle_pull(c[0].clone())
                        });
                        stream_pure(stream_cursor(pull, close))
                    }),
                )
            }),
        )
    })
}
fn native_stream_throttle_pull(state: V) -> V {
    V::effect(
        Instruction::Defer,
        vec![V::fun(vec![state], |c, _| {
            let state = &c[0];
            if state.index(7).read_reference().boolean()
                || state.index(6).read_reference().boolean()
            {
                return stream_pure(stream_done());
            }
            let take = V::bind(
                native_operation("std/queue::take", vec![state.index(1)]),
                V::fun(vec![state.clone()], |c, message| {
                    native_stream_throttle_message(c[0].clone(), message)
                }),
            );
            if state.index(5).read_reference().boolean() {
                return take;
            }
            state.index(5).write_reference(V::Bool(true));
            branch_then(branch_ask(&state.index(0)), take)
        })],
    )
}
fn native_stream_throttle_message(state: V, message: V) -> V {
    if branch_side(&message) == 1 {
        // The window's timer ended: reopen the window and keep waiting.
        state.index(4).write_reference(V::Bool(true));
        return branch_then(
            native_timer_finished(&state.index(3)),
            native_stream_throttle_pull(state),
        );
    }
    state.index(5).write_reference(V::Bool(false));
    let outcome = message.index(1);
    if outcome.tagged(BRANCH_ITEM) {
        if !state.index(4).read_reference().boolean() {
            return native_stream_throttle_pull(state);
        }
        state.index(4).write_reference(V::Bool(false));
        let timer = native_timer(state.index(2), state.index(1), V::Unit);
        return V::bind(
            native_operation("std/effect::fork", vec![timer]),
            V::fun(vec![state.index(3), outcome], |c, fiber| {
                c[0].write_reference(fiber);
                stream_pure(stream_item(c[1].payload()))
            }),
        );
    }
    if outcome.tagged(BRANCH_DONE) {
        state.index(6).write_reference(V::Bool(true));
    }
    branch_then(
        native_timer_stop(&state.index(3)),
        branch_result(&state.index(0), outcome),
    )
}

// `fromSignalBuffered`, `fromSignalDropping` and `fromSignalLatest`. Opening
// the stream subscribes to the Signal; `subscribe` passes the current value
// first and registers the observer in the same step. The observer puts each
// value in a Queue. Mode 0 waits for space, so the transaction that set the
// value waits too; modes 1 and 2 drop the oldest or the new value, as
// `bufferDropping` does. `ChangesOnly` skips the first value. Closing the
// stream unsubscribes and closes the Queue, which lets a waiting observer go
// on.
fn native_stream_from_signal(start: &V, mode: i64, capacity: V, signal: V) -> V {
    let emit_current = V::Bool(start.tagged("std/stream::EmitCurrent"));
    V::fun(
        vec![emit_current, V::Int(mode), capacity, signal],
        |c, _| {
            let queue = if matches!(c[1], V::Int(0)) {
                native_operation("std/queue::bounded", vec![c[2].clone()])
            } else {
                native_operation("std/queue::unbounded", vec![V::Unit])
            };
            V::bind(
                queue,
                V::fun(c.to_vec(), |c, queue| {
                    let observer = V::fun(
                        vec![queue.clone(), c[1].clone(), c[2].clone()],
                        |c, value| {
                            let offer = if matches!(c[1], V::Int(0)) {
                                // A closed Queue refuses the value; the stream
                                // has ended, so it is dropped.
                                let offer = V::effect(
                                    Instruction::Attempt,
                                    vec![native_operation(
                                        "std/queue::offer",
                                        vec![value, c[0].clone()],
                                    )],
                                );
                                // When it waits, the consumer that makes the
                                // space goes on first, to its next checkpoint.
                                V::bind(
                                    V::effect(
                                        Instruction::Concurrent(ConcurrentOperation::QueueFull),
                                        vec![c[0].clone(), c[2].clone()],
                                    ),
                                    V::fun(vec![offer], |c, full| {
                                        if full.boolean() {
                                            branch_then(c[0].clone(), branch_settle())
                                        } else {
                                            c[0].clone()
                                        }
                                    }),
                                )
                            } else {
                                V::effect(
                                    Instruction::Concurrent(ConcurrentOperation::QueueOfferBounded),
                                    vec![value, c[0].clone(), c[1].clone(), c[2].clone()],
                                )
                            };
                            branch_then(offer, branch_succeed(V::Unit))
                        },
                    );
                    // Reads the current value and registers the observer in
                    // one step, with no Fiber switch between them, so no
                    // change is lost or seen twice. The Queue is new and
                    // empty, so the current value fits without waiting.
                    let open = V::leaf(
                        vec![queue.clone(), observer, c[3].clone(), c[0].clone()],
                        |c, context| {
                            if c[3].boolean() {
                                let current = signal_current(&c[2]);
                                c[0].queue().buffer.borrow_mut().push_back(current);
                            }
                            Ok(signal_subscribe(c[2].clone(), c[1].clone(), context))
                        },
                    );
                    V::bind(
                        open,
                        V::fun(vec![queue], |c, subscription| {
                            let pull = V::fun(vec![c[0].clone()], |c, _| {
                                V::bind(
                                    native_operation("std/queue::take", vec![c[0].clone()]),
                                    V::fun(vec![], |_, value| stream_pure(stream_item(value))),
                                )
                            });
                            let close = V::fun(vec![c[0].clone(), subscription], |c, _| {
                                branch_then(
                                    native_signal_operation(
                                        "std/signal::unsubscribe",
                                        vec![c[1].clone()],
                                    ),
                                    native_operation("std/queue::close", vec![c[0].clone()]),
                                )
                            });
                            stream_pure(stream_cursor(pull, close))
                        }),
                    )
                }),
            )
        },
    )
}

#[cfg(test)]
mod stream_branch_tests {
    use super::*;

    fn array(values: &[i64]) -> V {
        native_stream_operation(
            "std/stream::fromArray",
            vec![V::Array(Shared::new(
                values.iter().map(|value| V::Int(*value)).collect(),
            ))],
        )
    }
    fn collect(source: V) -> NativeOutcome {
        NativeContext::default().root(native_stream_operation(
            "std/stream::runCollect",
            vec![source],
        ))
    }

    #[test]
    fn zip_pairs_until_the_shorter_side_ends() {
        enable_cycle_collection();
        let zipped =
            native_stream_operation("std/stream::zip", vec![array(&[1, 2]), array(&[3, 4, 5])]);
        match collect(zipped) {
            Ok(value) => assert_eq!(value.render(), "[(3, 1), (4, 2)]"),
            Err(NativeExit::Cancelled) => panic!("cancelled"),
            Err(NativeExit::Defect(errors)) => panic!(
                "defect {:?}",
                errors.iter().map(|e| e.value.clone()).collect::<Vec<_>>()
            ),
            Err(NativeExit::Failure(_)) => panic!("failure"),
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // Every value that reaches `debounce` restarts its timer. The stopped
    // timers must leave the consumer's scope, or a long stream keeps one
    // Fiber and one finalizer per value until it ends.
    #[test]
    fn debounce_removes_stopped_timers_from_the_consumer_scope() {
        enable_cycle_collection();
        let values: Vec<i64> = (1..=40).collect();
        let debounced = native_stream_operation(
            "std/stream::debounce",
            vec![native_duration(3_600_000_000_000), array(&values)],
        );
        let entries = V::reference(V::Int(-1));
        let plan = V::bind(
            stream_open(&debounced),
            V::fun(vec![entries.clone()], |c, cursor| {
                let count = V::leaf(vec![c[0].clone()], |c, context| {
                    let count: usize = context
                        .scopes
                        .iter()
                        .map(|scope| scope.children.len() + scope.finalizers.len())
                        .sum();
                    c[0].write_reference(V::Int(count as i64));
                    Ok(V::Unit)
                });
                V::bind(
                    stream_pull(&cursor),
                    V::fun(vec![cursor, count], |c, pulled| {
                        branch_then(
                            c[1].clone(),
                            branch_then(stream_close(&c[0]), branch_succeed(pulled)),
                        )
                    }),
                )
            }),
        );
        match NativeContext::default().root(plan) {
            Ok(value) => assert_eq!(value.render(), "std/prelude::Just 40"),
            _ => panic!("debounce should succeed"),
        }
        let V::Int(count) = entries.read_reference() else {
            unreachable!()
        };
        assert!(count < 10, "scope kept {count} entries");
        drop((debounced, entries));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // A Clock that fails must fail the stream, even while a pull waits for
    // a source that has nothing more. A Duration the native Clock cannot
    // read makes `sleep` end with a Defect.
    #[test]
    fn a_timer_defect_fails_a_stream_that_waits_for_its_source() {
        enable_cycle_collection();
        for operator in ["std/stream::debounce", "std/stream::throttleFirst"] {
            let never = V::Deferred(Shared::new(NativeDeferred::default()));
            let waits = native_stream_operation(
                "std/stream::fromEffect",
                vec![native_operation("std/deferred::await", vec![never])],
            );
            let source = native_stream_operation("std/stream::concat", vec![waits, array(&[1])]);
            let unreadable = V::adt("std/time::Duration", V::Unit);
            match collect(native_stream_operation(operator, vec![unreadable, source])) {
                Err(NativeExit::Defect(errors)) => assert!(
                    errors
                        .iter()
                        .any(|error| format!("{:?}", error.value).contains("Duration")),
                    "{operator}: unexpected defects"
                ),
                Ok(value) => panic!("{operator}: succeeded with {}", value.render()),
                Err(NativeExit::Cancelled) => panic!("{operator}: cancelled"),
                Err(NativeExit::Failure(_)) => panic!("{operator}: failure"),
            }
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    fn acquired(value: V, release: V) -> V {
        V::effect(
            Instruction::AcquireRelease,
            vec![branch_succeed(value), release],
        )
    }

    #[test]
    fn zip_closes_both_sides_before_awaiting_either_cleanup() {
        enable_cycle_collection();
        let gate = V::Deferred(Shared::new(NativeDeferred::default()));
        let wait = V::fun(vec![gate.clone()], |c, _| {
            native_operation("std/deferred::await", vec![c[0].clone()])
        });
        let open = V::fun(vec![gate], |c, _| {
            native_operation("std/deferred::succeed", vec![V::Unit, c[0].clone()])
        });
        let left =
            native_stream_operation("std/stream::fromEffect", vec![acquired(V::Int(1), wait)]);
        let right =
            native_stream_operation("std/stream::fromEffect", vec![acquired(V::Int(2), open)]);
        let zipped = native_stream_operation("std/stream::zip", vec![right, left]);
        let first = native_stream_operation("std/stream::take", vec![V::Int(1), zipped]);
        match collect(first) {
            Ok(value) => assert_eq!(value.render(), "[(1, 2)]"),
            _ => panic!("zip should succeed"),
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn zip_keeps_the_cleanup_defects_of_both_sides() {
        enable_cycle_collection();
        let die = |message: &'static str| {
            V::fun(vec![V::text(message)], |c, _| {
                native_effect_die(c[0].clone())
            })
        };
        let left = native_stream_operation(
            "std/stream::fromEffect",
            vec![acquired(V::Int(1), die("left cleanup"))],
        );
        let right = native_stream_operation(
            "std/stream::fromEffect",
            vec![acquired(V::Int(2), die("right cleanup"))],
        );
        let zipped = native_stream_operation("std/stream::zip", vec![right, left]);
        let first = native_stream_operation("std/stream::take", vec![V::Int(1), zipped]);
        match collect(first) {
            Err(NativeExit::Defect(errors)) => {
                for side in ["left cleanup", "right cleanup"] {
                    assert!(
                        errors.iter().any(|error| error.value.contains(side)),
                        "{side}"
                    );
                }
            }
            _ => panic!("zip should report both cleanup defects"),
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn buffer_reports_a_cleanup_defect_over_the_source_failure() {
        enable_cycle_collection();
        let release = V::fun(vec![], |_, _| native_effect_die(V::text("cleanup defect")));
        let failing = branch_then(
            acquired(V::Unit, release),
            native_operation("effect.fail", vec![V::text("source failure")]),
        );
        let source = native_stream_operation("std/stream::fromEffect", vec![failing]);
        let capacity =
            native_stream_operation("std/stream::bufferCapacity", vec![V::Int(2)]).payload();
        let buffered = native_stream_operation("std/stream::buffer", vec![capacity, source]);
        match collect(buffered) {
            Err(NativeExit::Defect(errors)) => assert!(errors
                .iter()
                .any(|error| error.value.contains("cleanup defect"))),
            _ => panic!("buffer should report the cleanup defect"),
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // The source ends normally, then its cleanup dies while the consumer
    // still has a value to take.
    #[test]
    fn buffer_discards_waiting_values_when_cleanup_dies_after_the_end() {
        enable_cycle_collection();
        let log = stream_cell(V::text(""));
        let note = |log: &V, text: &str| {
            V::leaf(vec![log.clone(), V::text(text)], |c, _| {
                let text = c[0].read_reference().render() + &c[1].render();
                c[0].write_reference(V::text(&text));
                Ok(V::Unit)
            })
        };
        let release = V::fun(vec![note(&log, "cleanup;")], |c, _| {
            branch_then(c[0].clone(), native_effect_die(V::text("cleanup defect")))
        });
        let values = V::fun(vec![], |_, _| array(&[1, 2]));
        let source = native_stream_operation(
            "std/stream::flatMap",
            vec![
                values,
                native_stream_operation("std/stream::fromEffect", vec![acquired(V::Unit, release)]),
            ],
        );
        let capacity =
            native_stream_operation("std/stream::bufferCapacity", vec![V::Int(3)]).payload();
        let buffered = native_stream_operation("std/stream::buffer", vec![capacity, source]);
        let step = V::fun(vec![log.clone()], |c, value| {
            let record = V::leaf(vec![c[0].clone(), value.clone()], |c, _| {
                let text = c[0].read_reference().render() + &c[1].render() + ";";
                c[0].write_reference(V::text(&text));
                Ok(V::Unit)
            });
            if !matches!(value, V::Int(1)) {
                return record;
            }
            branch_then(
                record,
                native_operation("std/effect::yieldNow", vec![V::Unit]),
            )
        });
        let result = NativeContext::default().root(native_stream_operation(
            "std/stream::runForEach",
            vec![step, buffered],
        ));
        assert!(matches!(result, Err(NativeExit::Defect(_))));
        assert_eq!(log.read_reference().render(), "1;cleanup;");
        drop((result, log));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // The failing source's cleanup waits for the consumer, which looks for a
    // second value only after that cleanup has started.
    #[test]
    fn buffer_failure_discards_waiting_values_before_cleanup() {
        enable_cycle_collection();
        let log = stream_cell(V::text(""));
        let started = V::Deferred(Shared::new(NativeDeferred::default()));
        let gate = V::Deferred(Shared::new(NativeDeferred::default()));
        let release = V::fun(vec![started.clone(), gate.clone()], |c, _| {
            branch_then(
                native_operation("std/deferred::succeed", vec![V::Unit, c[0].clone()]),
                branch_then(
                    native_operation("std/deferred::await", vec![c[1].clone()]),
                    branch_succeed(V::Unit),
                ),
            )
        });
        let failing = branch_then(
            V::effect(
                Instruction::AcquireRelease,
                vec![branch_succeed(V::Unit), release],
            ),
            native_operation("effect.fail", vec![V::text("boom")]),
        );
        let source = native_stream_operation(
            "std/stream::concat",
            vec![
                native_stream_operation("std/stream::fromEffect", vec![failing]),
                array(&[1, 2]),
            ],
        );
        let capacity =
            native_stream_operation("std/stream::bufferCapacity", vec![V::Int(2)]).payload();
        let buffered = native_stream_operation("std/stream::buffer", vec![capacity, source]);
        let step = V::fun(vec![log.clone(), started, gate], |c, value| {
            let record = V::leaf(vec![c[0].clone(), value.clone()], |c, _| {
                let text = c[0].read_reference().render() + &c[1].render() + ";";
                c[0].write_reference(V::text(&text));
                Ok(V::Unit)
            });
            if !matches!(value, V::Int(1)) {
                return record;
            }
            // The gate opens only after the consumer has pulled again.
            let finish = branch_then(
                native_operation("std/effect::yieldNow", vec![V::Unit]),
                native_operation("std/deferred::succeed", vec![V::Unit, c[2].clone()]),
            );
            branch_then(
                record,
                branch_then(
                    native_operation("std/deferred::await", vec![c[1].clone()]),
                    branch_then(
                        native_operation("std/effect::fork", vec![finish]),
                        branch_succeed(V::Unit),
                    ),
                ),
            )
        });
        let result = NativeContext::default().root(native_stream_operation(
            "std/stream::runForEach",
            vec![step, buffered],
        ));
        match result {
            Err(NativeExit::Failure(failure)) => assert_eq!(failure.value.render(), "boom"),
            _ => panic!("buffer should fail"),
        }
        assert_eq!(log.read_reference().render(), "1;");
        drop(log);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn buffer_failing_reports_a_failure_to_open_as_left() {
        enable_cycle_collection();
        let unopened = V::fun(vec![], |_, _| {
            native_operation("effect.fail", vec![V::text("open failed")])
        });
        let capacity =
            native_stream_operation("std/stream::bufferCapacity", vec![V::Int(2)]).payload();
        let buffered =
            native_stream_operation("std/stream::bufferFailing", vec![capacity, unopened]);
        match collect(buffered) {
            Err(NativeExit::Failure(failure)) => {
                assert_eq!(failure.value.render(), "std/prelude::Left open failed")
            }
            _ => panic!("bufferFailing should fail with Left"),
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
