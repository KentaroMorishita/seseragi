// Cold, resumable Effect machine. User callbacks return values/plans; they
// never recursively enter this interpreter. Frames and scopes own ordinary V
// handles, so the collector can discover every live continuation as a root.
pub type NativeOutcome = Result<V, NativeExit>;
#[derive(Clone)]
pub enum NativeExit {
    Failure(NativeDiagnostic<V>),
    Defect(Vec<NativeDiagnostic<String>>),
    Cancelled,
}
pub type NativeCode = fn(&[V], &mut NativeContext) -> NativeOutcome;
#[derive(Clone, Copy)]
enum Instruction {
    Native(NativeCode),
    ConsoleIo(NativeCode),
    Bind,
    Map,
    Defer,
    Scoped,
    AcquireRelease,
    Recover,
    MapError,
    Attempt,
    Release,
    Provide,
    // acquire, use, release: release runs masked after use ends in any way.
    Bracket,
    // Like Bracket for std/effect's bracket, ensuring and onCancel: the
    // release also learns how use ended, or runs only on cancellation.
    ExitBracket(ReleaseExit),
    Concurrent(ConcurrentOperation),
    FileSystem(NativeFileOperation),
    Stdin(NativeStdinOperation),
    ProcessSignalPull,
    ChildProcess(NativeChildOperation),
    // Captures: what an HTTP server Fiber waits for, its server or request,
    // and the handler of the requests it accepts.
    HttpServerWait,
    // A std/websocket operation; see runtime_websocket.rs for its captures.
    WebSocket(NativeWebSocketOperation),
    SignalTransaction,
    SignalSubscribe,
    // An operation that progresses outside the scheduler; see
    // runtime_external.rs. The captures go to its start function.
    External(NativeExternalStart),
}
/// What a bracket's release receives besides the resource.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReleaseExit {
    // Only the resource.
    Ignore,
    // The resource, then an std/effect::EffectExit. A defect in use reaches
    // the release as EffectCancelled, since EffectExit has no defect.
    Pass,
    // The resource, and the release runs only if use was cancelled.
    CancelOnly,
}
#[derive(Clone)]
pub struct EffectPlan {
    source: Option<&'static NativeSource>,
    instruction: Instruction,
    captures: Vec<V>,
}
impl V {
    fn effect(instruction: Instruction, captures: Vec<V>) -> Self {
        Self::Effect(Shared::new(EffectPlan {
            source: None,
            instruction,
            captures,
        }))
    }
    pub fn leaf(captures: Vec<V>, code: NativeCode) -> Self {
        Self::effect(Instruction::Native(code), captures)
    }
    pub fn bind(source: V, next: V) -> Self {
        Self::effect(Instruction::Bind, vec![source, next])
    }
    pub fn map(mapper: V, source: V) -> Self {
        Self::effect(Instruction::Map, vec![mapper, source])
    }
    fn plan(&self) -> (Instruction, Vec<V>) {
        let Self::Effect(value) = self else {
            panic!("Rust ABI: expected Effect")
        };
        (value.get().instruction, value.get().captures.clone())
    }
}

fn native_panic_message(error: Box<dyn Any + Send>) -> String {
    error
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "native host panic".into())
}
fn native_panic(error: Box<dyn Any + Send>) -> NativeExit {
    match error.downcast::<NativeDiagnostic<String>>() {
        Ok(error) => NativeExit::Defect(vec![*error]),
        Err(error) => NativeExit::defects(vec![native_panic_message(error).into()]),
    }
}
fn catch_native(action: impl FnOnce() -> NativeOutcome) -> NativeOutcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
        .unwrap_or_else(|error| Err(native_panic(error)))
}
enum NativeFrame {
    Source(Option<&'static NativeSource>),
    SignalPublication(SignalPublication),
    SignalSubscribe(V),
    Bind(V, Option<&'static NativeSource>),
    Map(V, Option<&'static NativeSource>),
    Recover(V, Option<&'static NativeSource>),
    MapError(V, Option<&'static NativeSource>),
    Attempt,
    Environment(V),
    Bracket(V, V, ReleaseExit, Option<&'static NativeSource>),
    Ensure(V, V, ReleaseExit, Option<&'static NativeSource>),
    Ensured {
        original: NativeOutcome,
        previous_mask: bool,
    },
    Register(V, Option<&'static NativeSource>),
    Scope,
    Cleanup {
        original: NativeOutcome,
        defects: Vec<NativeDiagnostic<String>>,
        previous_mask: bool,
    },
}
enum NativeState {
    Evaluate(V),
    YieldReturn(NativeOutcome),
    Return(NativeOutcome),
}
pub struct NativeContext {
    scopes: Vec<NativeScope>,
    cancelled: bool,
    masked: bool,
    // The Fiber started or a wait completed, and no checkpoint has come since.
    // A cancellation is observed at the next one, so what the wait delivered
    // is not lost.
    resumed: bool,
    // How many steps a cancellation has waited for that checkpoint.
    postponed: usize,
    checkpoints: usize,
    gc_every: usize,
    reclaimed: usize,
    pub peak_frames: usize,
    stdin: Rc<RefCell<NativeStdin>>,
    random: Rc<RefCell<NativeRandom>>,
    test: Option<Rc<RefCell<NativeTestEnvironment>>>,
    temporaries: Rc<RefCell<Vec<NativeTemporaryHandle>>>,
    process: Rc<RefCell<NativeProcess>>,
    /// The environment that `effects.service` reads. `provide` and
    /// `provideSome` replace it for one inner Effect; a forked Fiber starts
    /// with its parent's.
    environment: V,
}
impl Default for NativeContext {
    fn default() -> Self {
        Self {
            scopes: Vec::new(),
            cancelled: false,
            masked: false,
            resumed: false,
            postponed: 0,
            checkpoints: 0,
            gc_every: 512,
            reclaimed: 0,
            peak_frames: 0,
            stdin: Rc::default(),
            random: Rc::default(),
            test: None,
            temporaries: Rc::default(),
            process: Rc::default(),
            environment: V::Unit,
        }
    }
}
/// A root environment of opaque service tokens. Native operations reach their
/// host provider directly, so user code can only select and pass these on.
pub(crate) fn native_service_environment(services: &[&str]) -> V {
    V::Record(Shared::new(
        services
            .iter()
            .map(|service| ((*service).to_owned().into(), V::Unit))
            .collect(),
    ))
}
impl NativeContext {
    fn check_cancelled(&self) -> Result<(), NativeExit> {
        if self.cancelled && !self.masked && !self.resumed {
            Err(NativeExit::Cancelled)
        } else {
            Ok(())
        }
    }
    fn checkpoint(&mut self) -> Result<(), NativeExit> {
        self.checkpoints += 1;
        if self.gc_every > 0 && self.checkpoints % self.gc_every == 0 {
            // Tests ask for a collection at every checkpoint.
            let collection = if self.gc_every == 1 {
                collect_cycles()
            } else {
                collect_grown_cycles()
            };
            if let Ok(collection) = collection {
                self.reclaimed += collection.reclaimed;
            }
        }
        if self.cancelled && self.resumed && !self.masked {
            // A Fiber that never reaches a checkpoint is cancelled anyway.
            self.postponed += 1;
            self.resumed = self.postponed < NATIVE_YIELD_BUDGET;
        }
        self.check_cancelled()
    }
    // The checkpoint before a host operation starts.
    fn host_checkpoint(&mut self) -> Result<(), NativeExit> {
        self.reach_checkpoint();
        self.checkpoint()
    }
    fn complete_wait(&mut self) {
        if !self.masked {
            self.resumed = true;
        }
    }
    fn reach_checkpoint(&mut self) {
        if !self.masked {
            self.postponed = 0;
            self.resumed = false;
        }
    }
    pub fn root(&mut self, plan: V) -> NativeOutcome {
        assert!(
            self.scopes.is_empty(),
            "cannot reenter the native Effect machine"
        );
        NativeScheduler::run(self, plan)
    }
    fn cleanup(
        &mut self,
        stack: &mut Vec<NativeFrame>,
        original: NativeOutcome,
        defects: Vec<NativeDiagnostic<String>>,
        previous_mask: bool,
    ) -> NativeState {
        if let Some(next) = self
            .scopes
            .last_mut()
            .expect("closing native scope")
            .finalizers
            .pop()
        {
            stack.push(NativeFrame::Cleanup {
                original,
                defects,
                previous_mask,
            });
            NativeState::Evaluate(next)
        } else {
            let scope = self.scopes.pop().expect("closing native scope");
            for subscription in scope.process_signals {
                self.process.borrow_mut().close(subscription);
            }
            for subscription in scope.subscriptions {
                signal_unsubscribe(&subscription);
            }
            let root = scope.root;
            self.masked = previous_mask;
            NativeState::Return(if defects.is_empty() {
                if root {
                    // Root source evaluation has already produced its terminal
                    // outcome. Interrupt still waits for masked cleanup, but
                    // cannot replace an outcome committed before that request.
                    original
                } else {
                    original.and_then(|value| self.checkpoint().map(|_| value))
                }
            } else {
                Err(NativeExit::Defect(match original {
                    // They follow the defect that ended the scope.
                    Err(NativeExit::Defect(mut first)) => {
                        first.extend(defects);
                        first
                    }
                    _ => defects,
                }))
            })
        }
    }
}

#[derive(Default)]
struct NativeScope {
    root: bool,
    finalizers: Vec<V>,
    children: Vec<V>,
    subscriptions: Vec<V>,
    process_signals: Vec<usize>,
}
struct NativeMachine {
    context: NativeContext,
    stack: Vec<NativeFrame>,
    state: Option<NativeState>,
}
enum NativeTurn {
    Runnable,
    // Runnable after an operation that is a checkpoint, though it did not wait.
    Checkpoint,
    Operation(ConcurrentOperation, Vec<V>),
    FileSystem(NativeFileOperation, Vec<V>),
    Stdin(NativeStdinOperation, Vec<V>),
    ProcessSignalPull(usize),
    ChildProcess(NativeChildOperation, Vec<V>),
    HttpServerWait(Vec<V>),
    WebSocket(NativeWebSocketOperation, Vec<V>),
    CloseScope(NativeOutcome, bool),
    Complete(NativeOutcome),
    External(NativeExternalStart, Vec<V>),
}
impl NativeMachine {
    fn new(mut context: NativeContext, plan: V) -> Self {
        context.scopes.push(NativeScope {
            root: true,
            ..NativeScope::default()
        });
        let state = match context.checkpoint() {
            Ok(()) => NativeState::Evaluate(plan),
            Err(exit) => NativeState::Return(Err(exit)),
        };
        Self {
            context,
            stack: vec![NativeFrame::Scope],
            state: Some(state),
        }
    }
    fn resume(&mut self, outcome: NativeOutcome) {
        self.state = Some(NativeState::Return(outcome));
    }
    fn turn(&mut self) -> NativeTurn {
        let context = &mut self.context;
        let stack = &mut self.stack;
        let before = context.checkpoints;
        let mut state = self.state.take().expect("runnable native continuation");
        loop {
            context.peak_frames = context.peak_frames.max(stack.len());
            state = match state {
                NativeState::Evaluate(plan) => {
                    // Checked plans are immutable; no Ref borrow survives an
                    // instruction boundary or a call to user code.
                    let source = match &plan {
                        V::Effect(plan) => plan.get().source,
                        _ => None,
                    };
                    let (instruction, c) = plan.plan();
                    if source.is_some()
                        && matches!(
                            instruction,
                            Instruction::Native(_)
                                | Instruction::ConsoleIo(_)
                                | Instruction::Concurrent(_)
                                | Instruction::FileSystem(_)
                                | Instruction::Stdin(_)
                                | Instruction::ProcessSignalPull
                                | Instruction::ChildProcess(_)
                                | Instruction::External(_)
                                | Instruction::AcquireRelease
                        )
                    {
                        stack.push(NativeFrame::Source(source));
                    }
                    match instruction {
                        Instruction::SignalTransaction => {
                            signal_transaction(c[0].clone(), context, stack)
                        }
                        Instruction::SignalSubscribe => {
                            signal_start_subscription(c[1].clone(), c[0].clone(), context, stack)
                        }
                        Instruction::Native(code) => NativeState::Return(
                            context
                                .checkpoint()
                                .and_then(|_| catch_native(|| code(&c, context))),
                        ),
                        Instruction::ConsoleIo(code) => match context
                            .host_checkpoint()
                            .and_then(|_| catch_native(|| code(&c, context)))
                        {
                            Ok(value) => NativeState::YieldReturn(Ok(value)),
                            Err(error) => NativeState::Return(Err(error)),
                        },
                        Instruction::Concurrent(operation) => {
                            if let Err(exit) = context.checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::Operation(operation, c);
                            }
                        }
                        Instruction::FileSystem(operation) => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::FileSystem(operation, c);
                            }
                        }
                        Instruction::HttpServerWait => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::HttpServerWait(c);
                            }
                        }
                        Instruction::WebSocket(operation) => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::WebSocket(operation, c);
                            }
                        }
                        Instruction::External(start) => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::External(start, c);
                            }
                        }
                        Instruction::ChildProcess(operation) => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::ChildProcess(operation, c);
                            }
                        }
                        Instruction::Stdin(operation) => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                return NativeTurn::Stdin(operation, c);
                            }
                        }
                        Instruction::ProcessSignalPull => {
                            if let Err(exit) = context.host_checkpoint() {
                                NativeState::Return(Err(exit))
                            } else {
                                let V::Int(id) = c[0] else { unreachable!() };
                                return NativeTurn::ProcessSignalPull(id as usize);
                            }
                        }
                        Instruction::Bind => {
                            stack.push(NativeFrame::Bind(c[1].clone(), source));
                            NativeState::Evaluate(c[0].clone())
                        }
                        Instruction::Map => {
                            stack.push(NativeFrame::Map(c[0].clone(), source));
                            NativeState::Evaluate(c[1].clone())
                        }
                        Instruction::Defer => match context
                            .checkpoint()
                            .and_then(|_| catch_native(|| Ok(c[0].apply(V::Unit))))
                        {
                            Ok(next) => NativeState::Evaluate(next),
                            Err(exit) => NativeState::Return(Err(exit.at(source))),
                        },
                        Instruction::Scoped => {
                            context.scopes.push(NativeScope::default());
                            stack.push(NativeFrame::Scope);
                            NativeState::Evaluate(c[0].clone())
                        }
                        Instruction::AcquireRelease => {
                            stack.push(NativeFrame::Register(c[1].clone(), source));
                            NativeState::Evaluate(c[0].clone())
                        }
                        Instruction::Recover => {
                            stack.push(NativeFrame::Recover(c[0].clone(), source));
                            NativeState::Evaluate(c[1].clone())
                        }
                        Instruction::MapError => {
                            stack.push(NativeFrame::MapError(c[0].clone(), source));
                            NativeState::Evaluate(c[1].clone())
                        }
                        Instruction::Attempt => {
                            stack.push(NativeFrame::Attempt);
                            NativeState::Evaluate(c[0].clone())
                        }
                        // Captures: the environment or its projection, the
                        // inner Effect, and whether the first is a projection.
                        Instruction::Provide => match context.checkpoint().and_then(|_| {
                            catch_native(|| {
                                Ok(match c[2] {
                                    V::Bool(true) => c[0].apply(context.environment.clone()),
                                    _ => c[0].clone(),
                                })
                            })
                        }) {
                            Ok(environment) => {
                                let previous =
                                    std::mem::replace(&mut context.environment, environment);
                                stack.push(NativeFrame::Environment(previous));
                                NativeState::Evaluate(c[1].clone())
                            }
                            Err(exit) => NativeState::Return(Err(exit.at(source))),
                        },
                        Instruction::Bracket => {
                            stack.push(NativeFrame::Bracket(
                                c[1].clone(),
                                c[2].clone(),
                                ReleaseExit::Ignore,
                                source,
                            ));
                            NativeState::Evaluate(c[0].clone())
                        }
                        Instruction::ExitBracket(exit) => {
                            stack.push(NativeFrame::Bracket(
                                c[1].clone(),
                                c[2].clone(),
                                exit,
                                source,
                            ));
                            NativeState::Evaluate(c[0].clone())
                        }
                        Instruction::Release => match catch_native(|| Ok(c[0].apply(c[1].clone())))
                        {
                            Ok(next) => NativeState::Evaluate(next),
                            Err(exit) => NativeState::Return(Err(exit.at(source))),
                        },
                    }
                }
                NativeState::YieldReturn(result) => {
                    NativeState::Return(context.checkpoint().and_then(|_| result))
                }
                NativeState::Return(result) => {
                    let Some(frame) = stack.pop() else {
                        return NativeTurn::Complete(result);
                    };
                    match frame {
                        NativeFrame::Source(source) => {
                            NativeState::Return(result.map_err(|error| error.at(source)))
                        }
                        NativeFrame::SignalPublication(publication) => {
                            publication.resume(result, context, stack)
                        }
                        NativeFrame::SignalSubscribe(subscription) => {
                            signal_resume_subscription(subscription, result, context, stack)
                        }
                        NativeFrame::Bind(next, source) => match result {
                            Ok(value) => match context
                                .checkpoint()
                                .and_then(|_| catch_native(|| Ok(next.apply(value))))
                            {
                                Ok(plan) => NativeState::Evaluate(plan),
                                Err(exit) => NativeState::Return(Err(exit.at(source))),
                            },
                            error => NativeState::Return(error),
                        },
                        NativeFrame::Map(mapper, source) => match result {
                            Ok(value) => {
                                NativeState::Return(context.check_cancelled().and_then(|_| {
                                    catch_native(|| {
                                        Ok(match source {
                                            Some(source) => {
                                                native_source_value(source, || mapper.apply(value))
                                            }
                                            None => mapper.apply(value),
                                        })
                                    })
                                    .map_err(|exit| exit.at(source))
                                }))
                            }
                            error => NativeState::Return(error),
                        },
                        NativeFrame::Recover(handler, source) => match result {
                            Err(NativeExit::Failure(error)) => match context
                                .checkpoint()
                                .and_then(|_| catch_native(|| Ok(handler.apply(error.value))))
                            {
                                Ok(plan) => NativeState::Evaluate(plan),
                                Err(exit) => NativeState::Return(Err(exit.at(source))),
                            },
                            result => NativeState::Return(result),
                        },
                        // An acquired resource owns its release before any
                        // cancellation checkpoint can run.
                        NativeFrame::Bracket(using, release, exit, source) => match result {
                            Ok(resource) => {
                                stack.push(NativeFrame::Ensure(
                                    release,
                                    resource.clone(),
                                    exit,
                                    source,
                                ));
                                match catch_native(|| Ok(using.apply(resource))) {
                                    Ok(plan) => NativeState::Evaluate(plan),
                                    Err(exit) => NativeState::Return(Err(exit.at(source))),
                                }
                            }
                            error => NativeState::Return(error),
                        },
                        // The release is built only after `use` has ended.
                        NativeFrame::Ensure(release, resource, exit, source) => {
                            if exit == ReleaseExit::CancelOnly
                                && !matches!(result, Err(NativeExit::Cancelled))
                            {
                                NativeState::Return(result)
                            } else {
                                let observed = (exit == ReleaseExit::Pass).then(|| match &result {
                                    Ok(value) => {
                                        V::adt("std/effect::EffectSucceeded", value.clone())
                                    }
                                    Err(NativeExit::Failure(error)) => {
                                        V::adt("std/effect::EffectFailed", error.value.clone())
                                    }
                                    Err(NativeExit::Cancelled | NativeExit::Defect(_)) => {
                                        V::adt("std/effect::EffectCancelled", V::Unit)
                                    }
                                });
                                let previous_mask = std::mem::replace(&mut context.masked, true);
                                stack.push(NativeFrame::Ensured {
                                    original: result,
                                    previous_mask,
                                });
                                match catch_native(|| {
                                    let plan = release.apply(resource);
                                    Ok(match observed {
                                        Some(observed) => plan.apply(observed),
                                        None => plan,
                                    })
                                }) {
                                    Ok(plan) => NativeState::Evaluate(plan),
                                    Err(exit) => NativeState::Return(Err(exit.at(source))),
                                }
                            }
                        }
                        NativeFrame::Ensured {
                            original,
                            previous_mask,
                        } => {
                            context.masked = previous_mask;
                            NativeState::Return(match result {
                                Ok(_) => {
                                    original.and_then(|value| context.checkpoint().map(|_| value))
                                }
                                // A release defect follows a defect of use.
                                Err(NativeExit::Defect(errors)) => match original {
                                    Err(NativeExit::Defect(mut first)) => {
                                        first.extend(errors);
                                        Err(NativeExit::Defect(first))
                                    }
                                    _ => Err(NativeExit::Defect(errors)),
                                },
                                Err(NativeExit::Failure(_)) => Err(NativeExit::defects(vec![
                                    "Effect finalizer produced a typed failure".into(),
                                ])),
                                Err(NativeExit::Cancelled) => Err(NativeExit::defects(vec![
                                    "Effect finalizer was cancelled".into(),
                                ])),
                            })
                        }
                        NativeFrame::Attempt => NativeState::Return(match result {
                            Ok(value) => context
                                .check_cancelled()
                                .map(|_| V::adt("std/prelude::Right", value)),
                            Err(NativeExit::Failure(error)) => context
                                .check_cancelled()
                                .map(|_| V::adt("std/prelude::Left", error.value)),
                            error => error,
                        }),
                        NativeFrame::MapError(handler, source) => match result {
                            Err(NativeExit::Failure(error)) => {
                                NativeState::Return(context.check_cancelled().and_then(|_| {
                                    catch_native(|| {
                                        Err(NativeExit::Failure(NativeDiagnostic {
                                            value: match source {
                                                Some(source) => native_source_value(source, || {
                                                    handler.apply(error.value)
                                                }),
                                                None => handler.apply(error.value),
                                            },
                                            source: error.source.or(source),
                                        }))
                                    })
                                }))
                            }
                            result => NativeState::Return(result),
                        },
                        NativeFrame::Environment(previous) => {
                            context.environment = previous;
                            NativeState::Return(result)
                        }
                        NativeFrame::Register(release, source) => match result {
                            Ok(resource) => {
                                let release = V::Effect(Shared::new(EffectPlan {
                                    source,
                                    instruction: Instruction::Release,
                                    captures: vec![release, resource.clone()],
                                }));
                                // A finalizer runs in the environment of its
                                // acquisition, even when its scope closes
                                // outside that provide.
                                let release = match &context.environment {
                                    V::Unit => release,
                                    environment => V::effect(
                                        Instruction::Provide,
                                        vec![environment.clone(), release, V::Bool(false)],
                                    ),
                                };
                                context
                                    .scopes
                                    .last_mut()
                                    .expect("owning native scope")
                                    .finalizers
                                    .push(release);
                                // A successful acquisition owns its finalizer
                                // BEFORE the next cancellation checkpoint.
                                NativeState::Return(context.checkpoint().map(|_| resource))
                            }
                            error => NativeState::Return(error),
                        },
                        NativeFrame::Scope => {
                            let previous_mask = std::mem::replace(&mut context.masked, true);
                            return NativeTurn::CloseScope(result, previous_mask);
                        }
                        NativeFrame::Cleanup {
                            original,
                            mut defects,
                            previous_mask,
                        } => {
                            match result {
                                Ok(_) => {}
                                Err(NativeExit::Defect(errors)) => defects.extend(errors),
                                Err(NativeExit::Failure(_)) => {
                                    defects.push("Effect finalizer produced a typed failure".into())
                                }
                                Err(NativeExit::Cancelled) => {
                                    defects.push("Effect finalizer was cancelled".into())
                                }
                            }
                            context.cleanup(stack, original, defects, previous_mask)
                        }
                    }
                }
            };

            // Only Effect checkpoints yield. A pure callback runs to completion.
            if context.checkpoints != before {
                let checkpoint = matches!(state, NativeState::YieldReturn(_));
                self.state = Some(state);
                return if checkpoint {
                    NativeTurn::Checkpoint
                } else {
                    NativeTurn::Runnable
                };
            }
        }
    }
}

pub fn native_operation(name: &str, args: Vec<V>) -> V {
    if let Some(operation) = ConcurrentOperation::named(name) {
        return V::effect(Instruction::Concurrent(operation), args);
    }
    match name {
        "std/effect::fromEither" | "std/prelude::fromEither" | "effect.fromEither" => {
            V::leaf(args, |c, _| {
                let V::Adt(value) = &c[0] else {
                    panic!("Rust ABI: expected Either")
                };
                match value.get().0 {
                    "std/prelude::Left" => Err(NativeExit::failure(value.get().1.clone())),
                    "std/prelude::Right" => Ok(value.get().1.clone()),
                    _ => panic!("Rust ABI: Either owner"),
                }
            })
        }
        "stdin.readLine" | "std/prelude::readLine" | "std/stdin::readLine" => {
            native_stdin_operation(name, args)
        }
        "std/effect::succeed" | "effect.succeed" => V::leaf(args, |c, _| Ok(c[0].clone())),
        "std/effect::fail" | "effect.fail" => {
            V::leaf(args, |c, _| Err(NativeExit::failure(c[0].clone())))
        }
        "std/effect::defer" => V::effect(Instruction::Defer, args),
        "std/effect::scoped" => V::effect(Instruction::Scoped, args),
        "std/effect::acquireRelease" => V::effect(Instruction::AcquireRelease, args),
        "std/effect::bracket" => V::effect(Instruction::ExitBracket(ReleaseExit::Pass), args),
        // finalizer, effect: a bracket around a Unit resource.
        "std/effect::ensuring" | "std/effect::onCancel" => {
            let [finalizer, effect]: [V; 2] = args
                .try_into()
                .unwrap_or_else(|_| panic!("Rust ABI: {name} arity"));
            V::effect(
                Instruction::ExitBracket(if name == "std/effect::ensuring" {
                    ReleaseExit::Ignore
                } else {
                    ReleaseExit::CancelOnly
                }),
                vec![
                    native_operation("effect.succeed", vec![V::Unit]),
                    V::fun(vec![effect], |c, _| c[0].clone()),
                    V::fun(vec![finalizer], |c, _| c[0].clone()),
                ],
            )
        }
        "std/effect::recover" => V::effect(Instruction::Recover, args),
        "std/effect::mapError" | "effect.mapError" => V::effect(Instruction::MapError, args),
        "std/effect::flatMap" => V::bind(args[0].clone(), args[1].clone()),
        "std/effect::service" => V::leaf(args, |c, context| {
            Ok(c[0].apply(context.environment.clone()))
        }),
        "std/effect::provide" => V::effect(
            Instruction::Provide,
            vec![args[0].clone(), args[1].clone(), V::Bool(false)],
        ),
        "std/effect::provideSome" => V::effect(
            Instruction::Provide,
            vec![args[0].clone(), args[1].clone(), V::Bool(true)],
        ),
        "std/semaphore::withPermit" => native_with_permit(args[0].clone(), args[1].clone()),
        "std/ref::make" => V::leaf(args, |c, _| Ok(V::reference(c[0].clone()))),
        "std/ref::get" => V::leaf(args, |c, _| Ok(c[0].read_reference())),
        "std/ref::set" => V::leaf(args, |c, _| {
            c[1].write_reference(c[0].clone());
            Ok(V::Unit)
        }),
        "std/ref::update" => V::leaf(args, |c, _| {
            let next = c[0].apply(c[1].read_reference());
            c[1].write_reference(next);
            Ok(V::Unit)
        }),
        "std/ref::modify" => V::leaf(args, |c, _| {
            let pair = c[0].apply(c[1].read_reference());
            let result = pair.index(0);
            c[1].write_reference(pair.index(1));
            Ok(result)
        }),
        "std/prelude::println" | "console.println" | "std/console::println" => V::effect(
            Instruction::ConsoleIo(|c, context| {
                if let Some(provider) = native_console_provider() {
                    return provider(NativeConsoleOperation::PrintLine, c);
                }
                native_context_console(context, false, &format!("{}\n", console_text(&c[0])))
            }),
            args,
        ),
        "std/prelude::print" | "console.print" | "std/console::print" => V::effect(
            Instruction::ConsoleIo(|c, context| {
                if let Some(provider) = native_console_provider() {
                    return provider(NativeConsoleOperation::Print, c);
                }
                native_context_console(context, false, console_text(&c[0]))
            }),
            args,
        ),
        "std/console::error" => V::effect(
            Instruction::ConsoleIo(|c, context| {
                if let Some(provider) = native_console_provider() {
                    return provider(NativeConsoleOperation::Error, c);
                }
                native_context_console(context, true, console_text(&c[0]))
            }),
            args,
        ),
        "std/console::errorLine" => V::effect(
            Instruction::ConsoleIo(|c, context| {
                if let Some(provider) = native_console_provider() {
                    return provider(NativeConsoleOperation::ErrorLine, c);
                }
                native_context_console(context, true, &format!("{}\n", console_text(&c[0])))
            }),
            args,
        ),
        "std/console::flush" => V::leaf(args, |c, context| {
            if let Some(provider) = native_console_provider() {
                return provider(NativeConsoleOperation::Flush, c);
            }
            native_context_console(context, false, "")?;
            native_context_console(context, true, "")
        }),
        _ => panic!("Rust ABI: unsupported native operation {name}"),
    }
}

/// A Console operation that an embedding host performs instead of the
/// process streams. Its discriminant is the program WASM wire code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeConsoleOperation {
    Print = 0,
    PrintLine = 1,
    Error = 2,
    ErrorLine = 3,
    Flush = 4,
}
pub type NativeConsoleProvider = fn(NativeConsoleOperation, &[V]) -> NativeOutcome;
thread_local! {
    static NATIVE_CONSOLE_PROVIDER: std::cell::Cell<Option<NativeConsoleProvider>> =
        const { std::cell::Cell::new(None) };
}
/// Routes every later Console operation of this thread to `provider`. A
/// program WASM library installs it once; native executables never do.
/// An `effect fn` calling itself in tail position applies its already
/// evaluated arguments once the Effect machine reaches this step, so building
/// the Effect never recurses on the host stack.
pub fn native_defer_apply(function: V, arguments: Vec<V>) -> V {
    let mut captures = Vec::with_capacity(arguments.len() + 1);
    captures.push(function);
    captures.extend(arguments);
    V::effect(
        Instruction::Defer,
        vec![V::fun(captures, |captures, _| {
            captures[1..]
                .iter()
                .fold(captures[0].clone(), |function, argument| {
                    function.apply(argument.clone())
                })
        })],
    )
}

pub fn install_native_console_provider(provider: NativeConsoleProvider) {
    NATIVE_CONSOLE_PROVIDER.with(|slot| slot.set(Some(provider)));
}
fn native_console_provider() -> Option<NativeConsoleProvider> {
    NATIVE_CONSOLE_PROVIDER.with(std::cell::Cell::get)
}

fn native_context_console(context: &NativeContext, stderr: bool, text: &str) -> NativeOutcome {
    if let Some(environment) = &context.test {
        let mut environment = environment.borrow_mut();
        if stderr {
            environment.stderr.push_str(text);
        } else {
            environment.stdout.push_str(text);
        }
        Ok(V::Unit)
    } else if stderr {
        write_native_console(&mut std::io::stderr().lock(), text)
    } else {
        write_native_console(&mut std::io::stdout().lock(), text)
    }
}

fn console_text(value: &V) -> &str {
    let V::Text(text) = value else {
        panic!("Rust ABI: Console requires String; render values with Show first")
    };
    text.get()
}

fn write_native_console(writer: &mut impl std::io::Write, text: &str) -> NativeOutcome {
    writer
        .write_all(text.as_bytes())
        .and_then(|_| writer.flush())
        .map(|_| V::Unit)
        .map_err(|error| {
            NativeExit::failure(V::Record(Shared::new(Fields::from([
                ("kind".into(), V::text("console-error")),
                ("message".into(), V::text(&error.to_string())),
            ]))))
        })
}

pub fn run_native_entry(entry: impl FnOnce() -> V, trace: bool) -> i32 {
    run_native_program(entry, trace, true)
}
pub fn run_native_entry_with_show(entry: impl FnOnce() -> V, trace: bool, show: fn(V) -> V) -> i32 {
    run_native_program_with_show(entry, trace, true, show)
}
pub fn run_native_pure_entry(entry: impl FnOnce() -> V, trace: bool) -> i32 {
    run_native_program(entry, trace, false)
}
fn run_native_program(entry: impl FnOnce() -> V, trace: bool, effect: bool) -> i32 {
    run_native_program_with_show(entry, trace, effect, |value| V::text(&value.render()))
}
fn run_native_program_with_show(
    entry: impl FnOnce() -> V,
    trace: bool,
    effect: bool,
    show: fn(V) -> V,
) -> i32 {
    // This executable owns its single-thread runtime. Defects are reported
    // after managed scope cleanup, without the host panic hook printing early.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    if trace {
        enable_cycle_collection();
    }
    let mut context = NativeContext::default();
    let result = catch_native(|| {
        let value = entry();
        if effect {
            context.process.borrow_mut().install_shutdown()?;
            context.root(value)
        } else {
            println!("{}", value.render());
            Ok(V::Unit)
        }
    });
    let result = match catch_native(|| native_temporary_shutdown(&context)) {
        Ok(_) => result,
        Err(NativeExit::Defect(mut cleanup)) => {
            if let Err(NativeExit::Defect(original)) = result {
                cleanup.extend(original);
            }
            Err(NativeExit::Defect(cleanup))
        }
        Err(exit) => Err(exit),
    };
    let result = match result {
        Err(NativeExit::Failure(error)) => match catch_native(|| {
            let rendered = show(error.value);
            if !matches!(rendered, V::Text(_)) {
                panic!("Rust ABI: failure Show must return String");
            }
            Ok(rendered)
        }) {
            Ok(value) => Err(NativeExit::Failure(NativeDiagnostic {
                value,
                source: error.source,
            })),
            Err(exit) => Err(exit.at(error.source)),
        },
        result => result,
    };
    let code = match &result {
        Ok(_) => 0,
        Err(NativeExit::Failure(error)) => {
            if let Some(source) = error.source {
                eprint!("{source}: ");
            }
            let message = error.render();
            eprint!("{message}");
            if !message.ends_with('\n') {
                eprintln!();
            }
            1
        }
        Err(NativeExit::Defect(errors)) => {
            for (i, error) in errors.iter().enumerate() {
                if let Some(source) = error.source {
                    eprint!("{source}: ");
                }
                eprintln!(
                    "Seseragi {}: {error}",
                    if i == 0 {
                        "Defect"
                    } else {
                        "suppressed Defect"
                    }
                );
            }
            70
        }
        Err(NativeExit::Cancelled) => {
            if let Some(code) = context.process.borrow().signal_exit_code() {
                code
            } else {
                eprintln!("Seseragi cancelled");
                130
            }
        }
    };
    drop(result);
    drop(context);
    // Global roots outlive scope finalizers and returned values, including on
    // initialization failure. Only then can Ref cycles become unreachable.
    clear_globals();
    clear_dictionaries();
    let collection = collect_cycles().expect("native root released its Ref borrows");
    if std::env::var_os("SESERAGI_NATIVE_METRICS").is_some() {
        eprintln!(
            "native managed-live={} collected={} scanned={}",
            LIVE.with(Cell::get),
            collection.reclaimed,
            collection.scanned
        );
    }
    std::panic::set_hook(previous_hook);
    code
}

#[cfg(test)]
mod effect_tests {
    use super::*;
    fn succeed(value: V) -> V {
        native_operation("effect.succeed", vec![value])
    }
    #[test]
    fn cold_ref_effect_replays_and_failure_retains_arbitrary_values() {
        enable_cycle_collection();
        let cell = V::reference(V::Int(0));
        let increment = native_operation(
            "std/ref::update",
            vec![
                V::fun(vec![], |_, n| binary("+", n, V::Int(1))),
                cell.clone(),
            ],
        );
        assert_eq!(cell.read_reference().render(), "0");
        for _ in 0..2 {
            assert!(NativeContext {
                gc_every: 1,
                ..NativeContext::default()
            }
            .root(increment.clone())
            .is_ok());
        }
        assert_eq!(cell.read_reference().render(), "2");
        let error = V::adt("Error", cell.clone());
        let failed = native_operation("effect.fail", vec![error.clone()]);
        let Err(NativeExit::Failure(same)) = NativeContext {
            gc_every: 1,
            ..NativeContext::default()
        }
        .root(failed) else {
            panic!()
        };
        assert_eq!(same.node_id(), error.node_id());
        drop((same, error, increment, cell));
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn deep_binds_scopes_and_defer_do_not_use_the_host_stack() {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                for shape in 0..3 {
                    let mut plan = succeed(V::Int(42));
                    for _ in 0..100_000 {
                        plan = match shape {
                            0 => V::bind(plan, V::fun(vec![], |_, value| succeed(value))),
                            1 => V::effect(Instruction::Scoped, vec![plan]),
                            _ => V::effect(
                                Instruction::Defer,
                                vec![V::fun(vec![plan], |c, _| c[0].clone())],
                            ),
                        };
                    }
                    assert_eq!(
                        NativeContext {
                            gc_every: 1,
                            ..NativeContext::default()
                        }
                        .root(plan)
                        .ok()
                        .unwrap()
                        .render(),
                        "42"
                    );
                    assert_eq!(LIVE.with(Cell::get), 0);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn acquisition_registers_before_cancellation_and_masks_release() {
        enable_cycle_collection();
        let cell = V::reference(V::Int(0));
        let acquire = V::leaf(vec![], |_, ctx| {
            ctx.cancelled = true;
            Ok(V::Int(42))
        });
        let release = V::fun(vec![cell.clone()], |c, value| {
            native_operation("std/ref::set", vec![value, c[0].clone()])
        });
        let plan = native_operation("std/effect::acquireRelease", vec![acquire, release]);
        assert!(matches!(
            NativeContext {
                gc_every: 1,
                ..NativeContext::default()
            }
            .root(plan),
            Err(NativeExit::Cancelled)
        ));
        assert_eq!(cell.read_reference().render(), "42");
        drop(cell);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn finalizer_defects_do_not_skip_remaining_lifo_cleanup() {
        enable_cycle_collection();
        let log = V::reference(V::Int(0));
        let mut plan = V::leaf(vec![], |_, _| Err(NativeExit::failure(V::Int(7))));
        for digit in (1..=3).rev() {
            let release = V::fun(vec![log.clone(), V::Int(digit)], |c, _| {
                V::leaf(c.to_vec(), |c, _| {
                    c[0].write_reference(binary(
                        "+",
                        binary("*", c[0].read_reference(), V::Int(10)),
                        c[1].clone(),
                    ));
                    if c[1].render() == "2" {
                        Ok(V::Unit)
                    } else {
                        Err(NativeExit::defects(vec![format!(
                            "release {}",
                            c[1].render()
                        )]))
                    }
                })
            });
            let acquire = native_operation(
                "std/effect::acquireRelease",
                vec![succeed(V::Unit), release],
            );
            plan = V::bind(acquire, V::fun(vec![plan], |c, _| c[0].clone()));
        }
        let Err(NativeExit::Defect(errors)) = NativeContext {
            gc_every: 1,
            ..NativeContext::default()
        }
        .root(plan) else {
            panic!()
        };
        assert_eq!(errors, vec!["release 3", "release 1"]);
        assert_eq!(log.read_reference().render(), "321");
        drop(log);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn console_io_errors_are_typed_failures_and_keep_the_provider_shape() {
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let Err(NativeExit::Failure(error)) = write_native_console(&mut Broken, "hello") else {
            panic!()
        };
        assert_eq!(error.field("kind").render(), "console-error");
        assert!(!error.field("message").render().is_empty());
    }
}

#[cfg(test)]
mod prelude_effect_tests {
    use super::*;

    #[test]
    fn prelude_from_either_is_cold_and_preserves_the_left_value() {
        for name in ["std/prelude::fromEither", "effect.fromEither"] {
            for left in [false, true] {
                let payload = V::Record(Shared::new(Fields::from([("value".into(), V::Int(42))])));
                let plan = native_operation(
                    name,
                    vec![V::adt(
                        if left {
                            "std/prelude::Left"
                        } else {
                            "std/prelude::Right"
                        },
                        payload.clone(),
                    )],
                );
                for _ in 0..2 {
                    let result = NativeContext::default().root(plan.clone());
                    let value = match result {
                        Ok(value) if !left => value,
                        Err(NativeExit::Failure(value)) if left => value.value,
                        _ => panic!("wrong Either outcome"),
                    };
                    assert_eq!(value.field("value").render(), "42");
                    assert_eq!(value.node_id(), payload.node_id());
                }
            }
        }
    }
}
