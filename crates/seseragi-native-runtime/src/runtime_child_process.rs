fn native_child_record(fields: Vec<(&'static str, V)>) -> V {
    V::Record(Shared::new(
        fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    ))
}
fn native_child_config(tag: &'static str, value: V) -> V {
    native_left(V::adt(tag, value))
}
fn native_child_command(value: &V) -> Fields {
    assert!(
        value.tagged("std/child-process::Command"),
        "Rust ABI: Command owner"
    );
    value.payload().record_fields().clone()
}
fn native_child_with(value: &V, name: &'static str, field: V) -> V {
    let mut fields = native_child_command(value);
    fields.insert(name.into(), field);
    V::adt("std/child-process::Command", V::Record(Shared::new(fields)))
}
fn native_child_environment(name: &V, value: V, command: &V) -> V {
    let fields = native_child_command(command);
    let mut environment = fields["environment"].record_fields().clone();
    environment.insert(native_text(name).to_owned().into(), value);
    native_right(native_child_with(
        command,
        "environment",
        V::Record(Shared::new(environment)),
    ))
}
static NATIVE_EXTERNAL_CHILD_PROCESSES: std::sync::OnceLock<NativeExternalStart> =
    std::sync::OnceLock::new();

/// Routes the `run` functions to an external provider (spec 15.58). A
/// program calls it once, before `main` runs. The task receives the
/// operation name and the command; `runCaptured` adds its input bytes and
/// capture limit as an `Int`. `runStreaming` makes the calls that
/// `native_child_external_stream` describes.
pub fn native_use_external_child_processes(start: NativeExternalStart) {
    let _ = NATIVE_EXTERNAL_CHILD_PROCESSES.set(start);
}

/// A `Command` as an external provider receives it (spec 15.57).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeProviderCommand {
    /// `SearchPath` with the executable name, or `ExecutablePath` with the
    /// portable path text.
    pub executable: (&'static str, String),
    pub arguments: Vec<String>,
    /// The portable path text of `inDirectory`, or else the application
    /// root (`SESERAGI_APPLICATION_ROOT`) when set.
    pub directory: Option<String>,
    pub clear_environment: bool,
    /// Each name with its value, or `None` for `unsetEnvironment`, by name.
    pub environment: Vec<(String, Option<String>)>,
    pub termination_grace_milliseconds: i64,
    pub output_buffer_chunks: i64,
}

pub fn native_child_command_for_provider(command: &V) -> NativeProviderCommand {
    let fields = native_child_command(command);
    let executable = &fields["executable"];
    let executable = if executable.tagged("std/child-process::SearchPath") {
        ("SearchPath", native_text(&executable.payload()).to_owned())
    } else {
        (
            "ExecutablePath",
            native_path_to_provider(&executable.payload()),
        )
    };
    NativeProviderCommand {
        executable,
        arguments: native_child_array(&fields["arguments"])
            .iter()
            .map(|argument| native_text(argument).to_owned())
            .collect(),
        // Without `inDirectory` the child runs in the application root, as
        // with the built-in host and the TypeScript provider adapter.
        directory: match &fields["directory"] {
            V::Unit => std::env::var("SESERAGI_APPLICATION_ROOT")
                .ok()
                .filter(|directory| !directory.is_empty()),
            path => Some(native_path_to_provider(path)),
        },
        clear_environment: fields["clear"].boolean(),
        environment: fields["environment"]
            .record_fields()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    match value {
                        V::Unit => None,
                        value => Some(native_text(value).to_owned()),
                    },
                )
            })
            .collect(),
        termination_grace_milliseconds: native_child_int(&fields["grace"]),
        output_buffer_chunks: native_child_int(&fields["buffer"]),
    }
}

pub fn native_child_process_operation(name: &str, args: Vec<V>) -> V {
    if let Some(start) = NATIVE_EXTERNAL_CHILD_PROCESSES.get() {
        match (name, args.as_slice()) {
            ("std/child-process::runCaptured", [limit, input, command]) => {
                assert!(
                    limit.tagged("std/child-process::CaptureLimit"),
                    "Rust ABI: CaptureLimit owner"
                );
                return native_external_effect(
                    *start,
                    vec![
                        V::text(name),
                        command.clone(),
                        input.clone(),
                        limit.payload(),
                    ],
                );
            }
            ("std/child-process::runInherited", [command]) => {
                return native_external_effect(*start, vec![V::text(name), command.clone()]);
            }
            ("std/child-process::runStreaming", [input, command]) => {
                return native_child_external_stream(input.clone(), command.clone());
            }
            _ => {}
        }
    }
    match (name, args.as_slice()) {
        ("std/child-process::command", [executable]) => {
            if executable.tagged("std/child-process::SearchPath") {
                let value = executable.payload();
                let text = native_text(&value);
                if text.is_empty() {
                    return native_child_config("std/child-process::EmptyExecutableName", V::Unit);
                }
                if text.contains(['/', '\\']) {
                    return native_child_config(
                        "std/child-process::ExecutableNameContainsSeparator",
                        value,
                    );
                }
            } else {
                assert!(
                    executable.tagged("std/child-process::ExecutablePath"),
                    "Rust ABI: Executable owner"
                );
            }
            native_right(V::adt(
                "std/child-process::Command",
                native_child_record(vec![
                    ("executable", executable.clone()),
                    ("arguments", V::Array(Shared::new(vec![]))),
                    ("directory", V::Unit),
                    ("clear", V::Bool(false)),
                    ("environment", V::Record(Shared::new(Fields::new()))),
                    ("grace", V::Int(5000)),
                    ("buffer", V::Int(16)),
                ]),
            ))
        }
        (
            "std/child-process::addArgument" | "std/child-process::addArguments",
            [values, command],
        ) => {
            let mut arguments =
                native_child_array(&native_child_command(command)["arguments"]).to_vec();
            let values = if name.ends_with("::addArgument") {
                vec![values.clone()]
            } else {
                native_child_array(values).to_vec()
            };
            for (index, value) in values.iter().enumerate() {
                let text = native_text(value);
                if let Some(offset) = text.find('\0') {
                    return native_child_config(
                        "std/child-process::ArgumentContainsNul",
                        native_child_record(vec![
                            ("index", V::Int((arguments.len() + index) as i64)),
                            (
                                "offset",
                                V::Int(text[..offset].encode_utf16().count() as i64),
                            ),
                        ]),
                    );
                }
            }
            arguments.extend(values);
            native_right(native_child_with(
                command,
                "arguments",
                V::Array(Shared::new(arguments)),
            ))
        }
        ("std/child-process::inDirectory", [path, command]) => {
            native_child_with(command, "directory", path.clone())
        }
        ("std/child-process::setEnvironment", [name, value, command]) => {
            if native_text(name).contains('\0') {
                return native_child_config(
                    "std/child-process::EnvironmentNameContainsNul",
                    name.clone(),
                );
            }
            if native_text(value).contains('\0') {
                return native_child_config(
                    "std/child-process::EnvironmentValueContainsNul",
                    value.clone(),
                );
            }
            native_child_environment(name, value.clone(), command)
        }
        ("std/child-process::unsetEnvironment", [name, command]) => {
            if native_text(name).contains('\0') {
                return native_child_config(
                    "std/child-process::EnvironmentNameContainsNul",
                    name.clone(),
                );
            }
            native_child_environment(name, V::Unit, command)
        }
        ("std/child-process::clearEnvironment", [command]) => {
            native_child_with(command, "clear", V::Bool(true))
        }
        ("std/child-process::terminationGrace", [duration, command]) => native_child_with(
            command,
            "grace",
            V::Int(
                (native_duration_nanoseconds(duration).expect("canonical Duration") / 1_000_000)
                    as i64,
            ),
        ),
        ("std/child-process::outputBuffer", [capacity, command]) => {
            assert!(
                capacity.tagged("std/stream::BufferCapacity"),
                "Rust ABI: BufferCapacity owner"
            );
            native_child_with(command, "buffer", capacity.payload())
        }
        ("std/child-process::captureLimit", [V::Int(limit)]) => {
            if *limit <= 0 || *limit > 9_007_199_254_740_991 {
                native_child_config("std/child-process::InvalidCaptureLimit", V::Int(*limit))
            } else {
                native_right(V::adt("std/child-process::CaptureLimit", V::Int(*limit)))
            }
        }
        ("std/child-process::defaultCaptureLimit", [V::Unit]) => {
            V::adt("std/child-process::CaptureLimit", V::Int(8 * 1024 * 1024))
        }
        ("std/child-process::runCaptured", [limit, input, command]) => {
            assert!(
                limit.tagged("std/child-process::CaptureLimit"),
                "Rust ABI: CaptureLimit owner"
            );
            native_child_run(command.clone(), input.clone(), limit.payload())
        }
        ("std/child-process::runInherited", [command]) => {
            native_child_run(command.clone(), V::Unit, V::Unit)
        }
        ("std/child-process::runStreaming", [input, command]) => {
            native_child_stream(input.clone(), command.clone())
        }
        _ => panic!("Rust ABI: unadmitted child process operation"),
    }
}

#[derive(Clone, Copy)]
enum NativeChildOperation {
    Captured,
    Inherited,
    Event,
    Input,
    Close,
}
fn native_child_action(operation: NativeChildOperation, captures: Vec<V>) -> V {
    V::effect(Instruction::ChildProcess(operation), captures)
}
fn native_child_acquire(command: V, inherited: bool) -> V {
    V::effect(
        Instruction::AcquireRelease,
        vec![
            V::leaf(vec![command, V::Bool(inherited)], |c, _| {
                NativeChildResource::start(&c[0], c[1].boolean())
                    .map(|state| V::ChildProcess(Shared::new(state)))
            }),
            V::fun(vec![], |_, child| {
                native_child_action(NativeChildOperation::Close, vec![child])
            }),
        ],
    )
}
fn native_child_run(command: V, input: V, limit: V) -> V {
    let inherited = matches!(input, V::Unit);
    V::effect(
        Instruction::Scoped,
        vec![V::bind(
            native_child_acquire(command, inherited),
            V::fun(vec![input, limit], |c, child| {
                native_child_action(
                    if matches!(c[0], V::Unit) {
                        NativeChildOperation::Inherited
                    } else {
                        NativeChildOperation::Captured
                    },
                    vec![child, c[0].clone(), c[1].clone()],
                )
            }),
        )],
    )
}
fn native_child_map_error(plan: V) -> V {
    V::effect(
        Instruction::MapError,
        vec![V::fun(vec![], |_, error| native_right(error)), plan],
    )
}
fn native_child_pump(cursor: V, child: V) -> V {
    native_stream_defer(vec![cursor, child], |c, _| {
        V::bind(
            V::effect(
                Instruction::MapError,
                vec![
                    V::fun(vec![], |_, error| native_left(error)),
                    stream_pull(&c[0]),
                ],
            ),
            V::fun(c.to_vec(), |c, item| {
                let done = item.tagged("std/prelude::Nothing");
                let event = if done {
                    V::adt("std/child-process::CloseChildStdin", V::Unit)
                } else {
                    item.payload()
                };
                V::bind(
                    native_child_map_error(native_child_action(
                        NativeChildOperation::Input,
                        vec![c[1].clone(), event],
                    )),
                    V::fun(
                        c.to_vec()
                            .into_iter()
                            .chain([V::Bool(done)])
                            .collect::<Vec<_>>(),
                        |c, _| {
                            if c[2].boolean() {
                                stream_close(&c[0])
                            } else {
                                native_child_pump(c[0].clone(), c[1].clone())
                            }
                        },
                    ),
                )
            }),
        )
    })
}
fn native_child_stream_close(input: V, child: V, fiber: V) -> V {
    // Stop the child before interrupting a blocked stdin write.
    V::bind(
        native_child_map_error(native_child_action(
            NativeChildOperation::Close,
            vec![child],
        )),
        V::fun(vec![input, fiber], |c, _| {
            V::bind(
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::Interrupt),
                    vec![c[1].clone()],
                ),
                V::fun(vec![c[0].clone()], |c, _| stream_close(&c[0])),
            )
        }),
    )
}
fn native_child_stream_cursor(input: V, child: V, error: V, fiber: V) -> V {
    let close = V::fun(vec![input, child.clone(), fiber.clone()], |c, _| {
        native_child_stream_close(c[0].clone(), c[1].clone(), c[2].clone())
    });
    let pull = V::fun(vec![child, error, fiber, close.clone()], |c, _| {
        V::bind(
            native_child_action(NativeChildOperation::Event, c[..3].to_vec()),
            V::fun(vec![c[3].clone()], |c, event| {
                if event.tagged("std/prelude::Nothing")
                    || event.payload().tagged("std/child-process::ChildExitedWith")
                {
                    V::bind(
                        c[0].apply(V::Unit),
                        V::fun(vec![event], |c, _| stream_pure(c[0].clone())),
                    )
                } else {
                    stream_pure(event)
                }
            }),
        )
    });
    stream_cursor(pull, close)
}
fn native_child_stream_open(input: V, command: V) -> V {
    V::bind(
        native_child_map_error(native_child_acquire(command, false)),
        V::fun(vec![input], |c, child| {
            let error = stream_cell(V::Unit);
            let pump = V::effect(
                Instruction::Recover,
                vec![
                    V::fun(vec![error.clone()], |c, error| {
                        c[0].write_reference(error);
                        stream_pure(V::Unit)
                    }),
                    native_child_pump(c[0].clone(), child.clone()),
                ],
            );
            V::bind(
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::Fork),
                    vec![pump],
                ),
                V::fun(vec![c[0].clone(), child, error], |c, fiber| {
                    stream_pure(native_child_stream_cursor(
                        c[0].clone(),
                        c[1].clone(),
                        c[2].clone(),
                        fiber,
                    ))
                }),
            )
        }),
    )
}
fn native_child_stream(input: V, command: V) -> V {
    V::fun(vec![input, command], |c, _| {
        let opened = V::effect(
            Instruction::MapError,
            vec![
                V::fun(vec![], |_, error| native_left(error)),
                stream_open(&c[0]),
            ],
        );
        V::bind(
            V::effect(
                Instruction::AcquireRelease,
                vec![opened, V::fun(vec![], |_, cursor| stream_close(&cursor))],
            ),
            V::fun(vec![c[1].clone()], |c, input| {
                native_child_stream_open(input, c[0].clone())
            }),
        )
    })
}

// One call of a `runStreaming` session to the external provider's glue.
fn native_child_external(name: &str, arguments: Vec<V>) -> V {
    let start = NATIVE_EXTERNAL_CHILD_PROCESSES
        .get()
        .expect("Rust ABI: an external ChildProcesses session without its provider");
    let mut captures = vec![V::text(name)];
    captures.extend(arguments);
    native_external_effect(*start, captures)
}
// Pulls the input Stream each time the provider asks for an item.
fn native_child_external_pump(cursor: V, session: V) -> V {
    native_stream_defer(vec![cursor, session], |c, _| {
        V::bind(
            native_child_external("nextInput", vec![c[1].clone()]),
            V::fun(c.to_vec(), |c, requested| {
                if !requested.boolean() {
                    return stream_pure(V::Unit);
                }
                V::bind(
                    stream_pull(&c[0]),
                    V::fun(c.to_vec(), |c, item| {
                        if item.tagged("std/prelude::Nothing") {
                            return native_child_external("finishInput", vec![c[1].clone()]);
                        }
                        V::bind(
                            native_child_external("sendInput", vec![c[1].clone(), item.payload()]),
                            V::fun(c.to_vec(), |c, _| {
                                native_child_external_pump(c[0].clone(), c[1].clone())
                            }),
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
fn native_child_external_feed(cursor: V, session: V, error: V) -> V {
    let pump = V::effect(
        Instruction::Recover,
        vec![
            V::fun(vec![session.clone(), error], |c, error| {
                c[1].write_reference(error);
                native_child_external("failInput", vec![c[0].clone()])
            }),
            native_child_external_pump(cursor.clone(), session.clone()),
        ],
    );
    let closed = native_child_external("inputClosed", vec![session.clone()]);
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
                    V::fun(vec![session], |c, _| {
                        native_child_external("endInput", vec![c[0].clone()])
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
fn native_child_external_pull(session: V, error: V, fiber: V) -> V {
    V::bind(
        native_child_external("pullEvent", vec![session.clone()]),
        V::fun(vec![session, error, fiber], |c, step| match step {
            V::Unit => V::bind(
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::AwaitFiber),
                    vec![c[2].clone()],
                ),
                V::fun(c.to_vec(), |c, _| {
                    native_child_external_pull(c[0].clone(), c[1].clone(), c[2].clone())
                }),
            ),
            V::Bool(_) => V::leaf(vec![c[1].clone()], |c, _| {
                Err(NativeExit::failure(native_left(c[0].read_reference())))
            }),
            step => stream_pure(step),
        }),
    )
}
fn native_child_external_cursor(input: V, session: V, error: V, fiber: V) -> V {
    let pull = V::fun(vec![session.clone(), error, fiber.clone()], |c, _| {
        native_child_external_pull(c[0].clone(), c[1].clone(), c[2].clone())
    });
    let close = V::fun(vec![input, session, fiber], |c, _| {
        native_effect_then(
            native_child_external("closeStreaming", vec![c[1].clone()]),
            native_effect_then(
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::Interrupt),
                    vec![c[2].clone()],
                ),
                native_stream_defer(vec![c[0].clone()], |c, _| stream_close(&c[0])),
            ),
        )
    });
    stream_cursor(pull, close)
}
// `runStreaming` through an external provider. A session holds the
// subscription and the input's hand-over. The input feeds before the
// registration, because a provider may pull from its handler.
fn native_child_external_stream(input: V, command: V) -> V {
    V::fun(vec![input, command], |c, _| {
        let opened = V::effect(
            Instruction::MapError,
            vec![
                V::fun(vec![], |_, error| native_left(error)),
                stream_open(&c[0]),
            ],
        );
        let input = V::effect(
            Instruction::AcquireRelease,
            vec![opened, V::fun(vec![], |_, cursor| stream_close(&cursor))],
        );
        V::bind(
            input,
            V::fun(vec![c[1].clone()], |c, input| {
                let session = V::effect(
                    Instruction::AcquireRelease,
                    vec![
                        native_child_external("startStreaming", vec![]),
                        V::fun(vec![], |_, session| {
                            native_child_external("closeStreaming", vec![session])
                        }),
                    ],
                );
                V::bind(
                    session,
                    V::fun(vec![c[0].clone(), input], |c, session| {
                        let error = stream_cell(V::Unit);
                        let feed = native_child_external_feed(
                            c[1].clone(),
                            session.clone(),
                            error.clone(),
                        );
                        V::bind(
                            V::effect(
                                Instruction::Concurrent(ConcurrentOperation::Fork),
                                vec![feed],
                            ),
                            V::fun(
                                vec![c[0].clone(), c[1].clone(), session, error],
                                |c, fiber| {
                                    let cursor = native_child_external_cursor(
                                        c[1].clone(),
                                        c[2].clone(),
                                        c[3].clone(),
                                        fiber,
                                    );
                                    V::bind(
                                        native_child_external(
                                            "openStreaming",
                                            vec![c[2].clone(), c[0].clone()],
                                        ),
                                        V::fun(vec![cursor], |c, _| stream_pure(c[0].clone())),
                                    )
                                },
                            ),
                        )
                    }),
                )
            }),
        )
    })
}

#[cfg(test)]
mod child_process_config_tests {
    use super::*;

    #[test]
    fn argument_offsets_use_utf16_and_failed_updates_preserve_the_command() {
        let command = native_child_process_operation(
            "std/child-process::command",
            vec![V::adt("std/child-process::SearchPath", V::text("tool"))],
        )
        .payload();
        let error = native_child_process_operation(
            "std/child-process::addArguments",
            vec![
                V::Array(Shared::new(vec![V::text("first"), V::text("雪🙂\0")])),
                command.clone(),
            ],
        )
        .payload();
        assert!(error.tagged("std/child-process::ArgumentContainsNul"));
        assert_eq!(native_child_int(&error.payload().field("index")), 1);
        assert_eq!(native_child_int(&error.payload().field("offset")), 3);
        assert!(native_child_array(&native_child_command(&command)["arguments"]).is_empty());
        let edited = native_child_process_operation(
            "std/child-process::setEnvironment",
            vec![V::text("name"), V::text("value"), command.clone()],
        )
        .payload();
        assert!(native_child_command(&command)["environment"]
            .record_fields()
            .is_empty());
        assert_eq!(
            native_text(&native_child_command(&edited)["environment"].field("name")),
            "value"
        );
    }
}
