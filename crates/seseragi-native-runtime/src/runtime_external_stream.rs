// A Stream that an external provider serves as a subscription with an input
// Stream, such as `runStreaming` and `std/http.exchange` (spec 15.59). The
// glue of the service keeps the session; this side pulls the input, one item
// for each request of the provider, and the events.

/// One call of a session to the glue of `service`.
fn native_attached_call(service: &V, name: &str, arguments: Vec<V>) -> V {
    let start = match native_text(service) {
        "std/child-process::ChildProcesses" => NATIVE_EXTERNAL_CHILD_PROCESSES.get(),
        "std/http::HttpClient" => NATIVE_EXTERNAL_HTTP_CLIENT.get(),
        _ => None,
    };
    let Some(start) = start else {
        return V::leaf(vec![service.clone()], |captures, _| {
            Err(NativeExit::defects(vec![format!(
                "Rust ABI: no provider serves {}",
                native_text(&captures[0])
            )]))
        });
    };
    let mut captures = vec![V::text(name)];
    captures.extend(arguments);
    native_external_effect(*start, captures)
}
// Pulls the input Stream each time the provider asks for an item. Captures:
// the service, the input cursor and the session.
fn native_attached_pump(captures: Vec<V>) -> V {
    native_stream_defer(captures, |c, _| {
        V::bind(
            native_attached_call(&c[0], "nextInput", vec![c[2].clone()]),
            V::fun(c.to_vec(), |c, requested| {
                if !requested.boolean() {
                    return stream_pure(V::Unit);
                }
                V::bind(
                    stream_pull(&c[1]),
                    V::fun(c.to_vec(), |c, item| {
                        if item.tagged("std/prelude::Nothing") {
                            return native_attached_call(&c[0], "finishInput", vec![c[2].clone()]);
                        }
                        V::bind(
                            native_attached_call(
                                &c[0],
                                "sendInput",
                                vec![c[2].clone(), item.payload()],
                            ),
                            V::fun(c.to_vec(), |c, _| native_attached_pump(c.to_vec())),
                        )
                    }),
                )
            }),
        )
    })
}
// The Fiber that feeds the provider. The input Stream is cancelled as soon as
// the provider or the bridge closes the attachment. A failure stays in
// `error`: its type is the application's, so the provider gets only an opaque
// handle for it. However the Fiber ends, `endInput` tells the event pull.
fn native_attached_feed(service: V, cursor: V, session: V, error: V) -> V {
    let pump = V::effect(
        Instruction::Recover,
        vec![
            V::fun(vec![service.clone(), session.clone(), error], |c, error| {
                c[2].write_reference(error);
                native_attached_call(&c[0], "failInput", vec![c[1].clone()])
            }),
            native_attached_pump(vec![service.clone(), cursor.clone(), session.clone()]),
        ],
    );
    let closed = native_attached_call(&service, "inputClosed", vec![session.clone()]);
    let feed = native_effect_then(
        native_race(pump, closed),
        native_stream_defer(vec![cursor], |c, _| stream_close(&c[0])),
    );
    V::effect(
        Instruction::Scoped,
        vec![native_effect_then(
            V::effect(
                Instruction::AcquireRelease,
                vec![
                    stream_pure(V::Unit),
                    V::fun(vec![service, session], |c, _| {
                        native_attached_call(&c[0], "endInput", vec![c[1].clone()])
                    }),
                ],
            ),
            feed,
        )],
    )
}
// The next event. The provider's glue answers with a Stream step, or with
// `Bool` when the provider ended with the input's failure, or with `Unit`
// once when the feeding Fiber ends, whose defect then ends the Stream.
// Captures: the service, the session, the input's failure, the feeding Fiber,
// the failure for an input cancelled from inside, or Unit when that only
// ends the input, and whether a pull has taken the Fiber's outcome.
fn native_attached_pull(captures: Vec<V>) -> V {
    V::bind(
        native_attached_call(&captures[0], "pullEvent", vec![captures[1].clone()]),
        V::fun(captures, |c, step| match step {
            V::Unit => {
                c[5].write_reference(V::Bool(true));
                V::bind(
                    V::effect(
                        Instruction::Concurrent(ConcurrentOperation::AwaitFiber),
                        vec![c[3].clone()],
                    ),
                    V::fun(c.to_vec(), |c, exit| {
                        if exit.tagged("std/effect::FiberCancelled") && !matches!(c[4], V::Unit) {
                            return native_attached_fail(c[4].clone());
                        }
                        native_attached_pull(c.to_vec())
                    }),
                )
            }
            V::Bool(_) => native_attached_fail(c[2].read_reference()),
            step => stream_pure(step),
        }),
    )
}
fn native_attached_fail(error: V) -> V {
    V::leaf(vec![error], |c, _| Err(NativeExit::failure(c[0].clone())))
}
// Stops the feeding Fiber, unless a pull already took its outcome: its defect
// is reported once.
fn native_attached_stop(fiber: &V, ended: &V) -> V {
    native_stream_defer(vec![fiber.clone(), ended.clone()], |c, _| {
        if c[1].read_reference().boolean() {
            return stream_pure(V::Unit);
        }
        V::effect(
            Instruction::Concurrent(ConcurrentOperation::Interrupt),
            vec![c[0].clone()],
        )
    })
}
// Captures: the service, the input cursor, the session, the input's failure,
// the failure for a cancelled input and the feeding Fiber.
fn native_attached_cursor(c: &[V], fiber: V) -> V {
    let ended = stream_cell(V::Bool(false));
    let pull = V::fun(
        vec![
            c[0].clone(),
            c[2].clone(),
            c[3].clone(),
            fiber.clone(),
            c[4].clone(),
            ended.clone(),
        ],
        |c, _| native_attached_pull(c.to_vec()),
    );
    let close = V::fun(
        vec![c[0].clone(), c[1].clone(), c[2].clone(), fiber, ended],
        |c, _| {
            native_effect_then(
                native_attached_call(&c[0], "closeSession", vec![c[2].clone()]),
                native_effect_then(
                    native_attached_stop(&c[3], &c[4]),
                    native_stream_defer(vec![c[1].clone()], |c, _| stream_close(&c[0])),
                ),
            )
        },
    );
    stream_cursor(pull, close)
}
/// The Stream of a subscription with `input`, whose failures are already
/// those of the operation. A session holds the subscription and the input's
/// hand-over. The input feeds before the registration, because a provider may
/// pull from its handler. `cancelled` is the failure for an input cancelled
/// from inside, or Unit.
fn native_attached_stream(service: &'static str, input: V, request: V, cancelled: V) -> V {
    V::fun(vec![V::text(service), input, request, cancelled], |c, _| {
        let input = V::effect(
            Instruction::AcquireRelease,
            vec![
                stream_open(&c[1]),
                V::fun(vec![], |_, cursor| stream_close(&cursor)),
            ],
        );
        V::bind(
            input,
            V::fun(
                vec![c[0].clone(), c[2].clone(), c[3].clone()],
                |c, input| {
                    let session = V::effect(
                        Instruction::AcquireRelease,
                        vec![
                            native_attached_call(&c[0], "startSession", vec![]),
                            V::fun(vec![c[0].clone()], |c, session| {
                                native_attached_call(&c[0], "closeSession", vec![session])
                            }),
                        ],
                    );
                    V::bind(
                        session,
                        V::fun(
                            vec![c[0].clone(), input, c[1].clone(), c[2].clone()],
                            |c, session| {
                                native_attached_open(
                                    c[0].clone(),
                                    c[1].clone(),
                                    session,
                                    c[2].clone(),
                                    c[3].clone(),
                                )
                            },
                        ),
                    )
                },
            ),
        )
    })
}
fn native_attached_open(service: V, input: V, session: V, request: V, cancelled: V) -> V {
    let error = stream_cell(V::Unit);
    let feed = native_attached_feed(
        service.clone(),
        input.clone(),
        session.clone(),
        error.clone(),
    );
    V::bind(
        V::effect(
            Instruction::Concurrent(ConcurrentOperation::Fork),
            vec![feed],
        ),
        V::fun(
            vec![service, input, session, error, cancelled, request],
            |c, fiber| {
                let cursor = native_attached_cursor(c, fiber);
                V::bind(
                    native_attached_call(&c[0], "openSession", vec![c[2].clone(), c[5].clone()]),
                    V::fun(vec![cursor], |c, _| stream_pure(c[0].clone())),
                )
            },
        ),
    )
}
