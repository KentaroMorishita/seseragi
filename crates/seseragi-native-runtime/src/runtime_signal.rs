const SIGNAL_SOURCE: i64 = 0;
const SIGNAL_MAP: i64 = 1;
const SIGNAL_COMBINE: i64 = 2;
const SIGNAL_CONSTANT: i64 = 3;
const SIGNAL_DISTINCT: i64 = 4;
const SIGNAL_SWITCH: i64 = 5;
const SIGNAL_APPLY: i64 = 6;

type SignalSubscribers = BTreeMap<i64, Weak<Node<RefCell<V>>>>;
type SignalDependents = BTreeMap<usize, Weak<Node<RefCell<V>>>>;

// Signals own their upstream values. Scopes own subscriptions, while the
// publication registry keeps weak handles. Unsubscribe clears captured values.
thread_local! {
    static SIGNAL_SUBSCRIPTION_ORDER: Cell<i64> = const { Cell::new(0) };
    static SIGNAL_EPOCH: Cell<i64> = const { Cell::new(0) };
    static SIGNAL_PUBLICATION: Cell<bool> = const { Cell::new(false) };
    // By the source and then by the number of the subscription.
    static SIGNAL_SUBSCRIBERS: RefCell<BTreeMap<usize, SignalSubscribers>> = const { RefCell::new(BTreeMap::new()) };
    // By a signal, the signals derived from it that have a subscriber or lead
    // to one, by their own number. An update visits only these.
    static SIGNAL_DEPENDENTS: RefCell<BTreeMap<usize, SignalDependents>> = const { RefCell::new(BTreeMap::new()) };
    // The size of both registries at which entries of dropped signals go.
    static SIGNAL_REGISTRY_LIMIT: Cell<usize> = const { Cell::new(0) };
    static SIGNAL_TRANSACTIONS: RefCell<std::collections::VecDeque<V>> = const { RefCell::new(std::collections::VecDeque::new()) };
}

fn signal_record(fields: Vec<(&'static str, V)>) -> V {
    V::Record(Shared::new(
        fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    ))
}
fn signal_field(signal: &V, key: &str) -> V {
    signal.read_reference().field(key)
}
fn signal_fields(signal: &V, fields: Vec<(&'static str, V)>) {
    let V::Record(record) = signal.read_reference() else {
        panic!("Rust ABI: expected Signal state")
    };
    let mut record = record.get().clone();
    for (key, value) in fields {
        record.insert(key.into(), value);
    }
    signal.write_reference(V::Record(Shared::new(record)));
}
fn signal_int(signal: &V, key: &str) -> i64 {
    let V::Int(value) = signal_field(signal, key) else {
        panic!("Rust ABI: Signal integer")
    };
    value
}
fn signal_dependencies(signal: &V) -> Vec<V> {
    let V::Array(values) = signal_field(signal, "dependencies") else {
        panic!("Rust ABI: Signal dependencies")
    };
    values.get().clone()
}
fn signal_node(kind: i64, mapper: V, dependencies: Vec<V>, cached: V) -> V {
    let depth = signal_depth_above(&dependencies);
    V::reference(signal_record(vec![
        ("kind", V::Int(kind)),
        ("mapper", mapper),
        ("dependencies", V::Array(Shared::new(dependencies))),
        ("depth", V::Int(depth)),
        // The value and the revision are those of this epoch. Read them through
        // `signal_current` and `signal_revision`, which bring them up to date.
        ("cached", cached),
        ("epoch", V::Int(-1)),
        // The epoch in which the value last changed.
        ("revision", V::Int(0)),
        ("sourceRevision", V::Int(0)),
        ("innerRevision", V::Int(0)),
        ("published", V::Unit),
        ("subscriptionOrder", V::Int(0)),
    ]))
}
fn signal_revision(signal: &V) -> i64 {
    signal_settle(signal);
    signal_int(signal, "revision")
}
fn signal_current(signal: &V) -> V {
    signal_settle(signal);
    signal_field(signal, "cached")
}
fn signal_needs_refresh(signal: &V, epoch: i64) -> bool {
    signal_int(signal, "kind") != SIGNAL_SOURCE && signal_int(signal, "epoch") != epoch
}
// Signals can be derived from one another to any depth, so this keeps its own
// stack. Each signal is evaluated at most once in an epoch.
fn signal_settle(signal: &V) {
    let epoch = SIGNAL_EPOCH.with(Cell::get);
    if !signal_needs_refresh(signal, epoch) {
        return;
    }
    let mut waiting = vec![signal.clone()];
    while let Some(signal) = waiting.last() {
        if signal_needs_refresh(signal, epoch) {
            if let Some(unsettled) = signal_refresh(signal, epoch) {
                waiting.push(unsettled);
                continue;
            }
        }
        waiting.pop();
    }
}
// Brings the signal up to date, or returns one that must be up to date first.
fn signal_refresh(signal: &V, epoch: i64) -> Option<V> {
    let kind = signal_int(signal, "kind");
    let mut dependencies = signal_dependencies(signal);
    // Whether the inner signal of `switchMap` matters is not known yet.
    let required = if kind == SIGNAL_SWITCH {
        1
    } else {
        dependencies.len()
    };
    if let Some(unsettled) = dependencies[..required]
        .iter()
        .find(|dependency| signal_needs_refresh(dependency, epoch))
    {
        return Some(unsettled.clone());
    }
    let settled = |dependency: &V| signal_field(dependency, "cached");
    let mapper = signal_field(signal, "mapper");
    let mut revision = signal_int(signal, "revision");
    let value = match kind {
        SIGNAL_MAP => mapper.apply(settled(&dependencies[0])),
        SIGNAL_COMBINE => mapper
            .apply(settled(&dependencies[0]))
            .apply(settled(&dependencies[1])),
        SIGNAL_CONSTANT => settled(signal),
        SIGNAL_APPLY => settled(&dependencies[0]).apply(settled(&dependencies[1])),
        SIGNAL_DISTINCT => {
            let mut cached = settled(signal);
            let next_revision = signal_int(&dependencies[0], "revision");
            if next_revision != signal_int(signal, "sourceRevision") {
                let next = settled(&dependencies[0]);
                let equal = mapper.apply(cached.clone()).apply(next.clone()).boolean();
                signal_fields(signal, vec![("sourceRevision", V::Int(next_revision))]);
                if !equal {
                    cached = next;
                    revision = epoch;
                }
            }
            cached
        }
        SIGNAL_SWITCH => {
            let outer_revision = signal_int(&dependencies[0], "revision");
            if outer_revision != signal_int(signal, "sourceRevision") {
                let selected = mapper.apply(settled(&dependencies[0]));
                let previous = std::mem::replace(&mut dependencies[1], selected);
                signal_fields(
                    signal,
                    vec![
                        ("sourceRevision", V::Int(outer_revision)),
                        // No revision equals this, so the new signal counts as
                        // a change.
                        ("innerRevision", V::Int(-1)),
                        ("depth", V::Int(signal_depth_above(&dependencies))),
                        ("dependencies", V::Array(Shared::new(dependencies.clone()))),
                    ],
                );
                if signal_watched(signal) {
                    signal_link_dependencies(signal);
                    let kept = dependencies
                        .iter()
                        .any(|dependency| dependency.node_id() == previous.node_id());
                    if !kept && signal_unlink(&previous, signal) {
                        signal_unlink_unwatched(&previous);
                    }
                }
            }
            if signal_needs_refresh(&dependencies[1], epoch) {
                return Some(dependencies[1].clone());
            }
            let inner_revision = signal_int(&dependencies[1], "revision");
            if inner_revision != signal_int(signal, "innerRevision") {
                signal_fields(signal, vec![("innerRevision", V::Int(inner_revision))]);
                revision = epoch;
            }
            settled(&dependencies[1])
        }
        _ => panic!("Rust ABI: Signal kind"),
    };
    if !matches!(kind, SIGNAL_DISTINCT | SIGNAL_SWITCH) {
        revision = dependencies
            .iter()
            .map(|dependency| signal_int(dependency, "revision"))
            .max()
            .unwrap_or(0);
    }
    signal_fields(
        signal,
        vec![
            ("cached", value),
            ("revision", V::Int(revision)),
            ("epoch", V::Int(epoch)),
        ],
    );
    None
}
fn signal_depth_above(dependencies: &[V]) -> i64 {
    dependencies
        .iter()
        .map(|dependency| signal_int(dependency, "depth") + 1)
        .max()
        .unwrap_or(0)
}
fn signal_id(signal: &V) -> usize {
    signal.node_id().expect("Signal reference")
}
fn signal_has_subscriber(signal: &V) -> bool {
    SIGNAL_SUBSCRIBERS.with(|subscribers| {
        subscribers
            .borrow()
            .get(&signal_id(signal))
            .is_some_and(|own| own.values().any(|weak| weak.strong_count() > 0))
    })
}
fn signal_watched(signal: &V) -> bool {
    signal_has_subscriber(signal)
        || SIGNAL_DEPENDENTS.with(|dependents| {
            dependents
                .borrow()
                .get(&signal_id(signal))
                .is_some_and(|own| own.values().any(|weak| weak.strong_count() > 0))
        })
}
// Makes the signals that this one is derived from lead to it.
fn signal_link_dependencies(signal: &V) {
    let mut waiting = vec![signal.clone()];
    while let Some(dependent) = waiting.pop() {
        let V::Reference(handle) = &dependent else {
            panic!("Rust ABI: Signal reference")
        };
        let weak = Rc::downgrade(handle.0.as_ref().unwrap());
        for dependency in signal_dependencies(&dependent) {
            let watched = signal_watched(&dependency);
            SIGNAL_DEPENDENTS.with(|dependents| {
                dependents
                    .borrow_mut()
                    .entry(signal_id(&dependency))
                    .or_default()
                    .insert(signal_id(&dependent), weak.clone());
            });
            if !watched {
                waiting.push(dependency);
            }
        }
    }
}
// Returns whether the dependency led to the signal.
fn signal_unlink(dependency: &V, dependent: &V) -> bool {
    SIGNAL_DEPENDENTS.with(|dependents| {
        let mut dependents = dependents.borrow_mut();
        let Some(own) = dependents.get_mut(&signal_id(dependency)) else {
            return false;
        };
        let linked = own.remove(&signal_id(dependent)).is_some();
        if own.is_empty() {
            dependents.remove(&signal_id(dependency));
        }
        linked
    })
}
// Undoes `signal_link_dependencies` for each signal that nothing watches any
// more.
fn signal_unlink_unwatched(signal: &V) {
    let mut waiting = vec![signal.clone()];
    while let Some(dependent) = waiting.pop() {
        if signal_watched(&dependent) {
            continue;
        }
        for dependency in signal_dependencies(&dependent) {
            if signal_unlink(&dependency, &dependent) {
                waiting.push(dependency);
            }
        }
    }
}
// The signals with a subscriber that a change can reach, in the order in which
// they got their first.
fn signal_subscribed_from(changed: Vec<V>) -> Vec<V> {
    let mut reached = std::collections::BTreeSet::new();
    let mut sources = Vec::new();
    let mut waiting = changed;
    while let Some(signal) = waiting.pop() {
        if !reached.insert(signal_id(&signal)) {
            continue;
        }
        SIGNAL_DEPENDENTS.with(|dependents| {
            if let Some(own) = dependents.borrow().get(&signal_id(&signal)) {
                waiting.extend(
                    own.values()
                        .filter_map(Weak::upgrade)
                        .map(|node| V::Reference(Shared(Some(node)))),
                );
            }
        });
        if signal_has_subscriber(&signal) {
            sources.push(signal);
        }
    }
    sources.sort_by_key(|source| signal_int(source, "subscriptionOrder"));
    sources
}
// A signal or a subscription can be dropped without `unsubscribe`, as when the
// whole context ends. Its entries go once the registries have doubled.
fn signal_forget_dropped() {
    let size = || {
        SIGNAL_SUBSCRIBERS.with(|own| own.borrow().len())
            + SIGNAL_DEPENDENTS.with(|own| own.borrow().len())
    };
    if size() < SIGNAL_REGISTRY_LIMIT.with(Cell::get) {
        return;
    }
    SIGNAL_SUBSCRIBERS.with(|subscribers| {
        subscribers.borrow_mut().retain(|_, own| {
            own.retain(|_, weak| weak.strong_count() > 0);
            !own.is_empty()
        });
    });
    SIGNAL_DEPENDENTS.with(|dependents| {
        dependents.borrow_mut().retain(|_, own| {
            own.retain(|_, weak| weak.strong_count() > 0);
            !own.is_empty()
        });
    });
    SIGNAL_REGISTRY_LIMIT.with(|limit| limit.set((2 * size()).max(64)));
}
fn signal_live_subscribers(subscribers: &mut SignalSubscribers) -> Vec<V> {
    subscribers.retain(|_, weak| weak.strong_count() > 0);
    subscribers
        .values()
        .filter_map(Weak::upgrade)
        .map(|node| V::Reference(Shared(Some(node))))
        .collect()
}
fn signal_subscribers(source: &V) -> Vec<V> {
    SIGNAL_SUBSCRIBERS.with(|subscribers| {
        subscribers
            .borrow_mut()
            .get_mut(&source.node_id().unwrap())
            .map_or_else(Vec::new, signal_live_subscribers)
    })
}
fn signal_unsubscribe(subscription: &V) {
    if matches!(subscription.read_reference(), V::Unit) {
        return;
    }
    let signal = signal_field(subscription, "source");
    let source = signal_id(&signal);
    let number = signal_int(subscription, "number");
    subscription.write_reference(V::Unit);
    SIGNAL_SUBSCRIBERS.with(|subscribers| {
        let mut subscribers = subscribers.borrow_mut();
        if let Some(own) = subscribers.get_mut(&source) {
            own.remove(&number);
            if own.is_empty() {
                subscribers.remove(&source);
            }
        }
    });
    signal_unlink_unwatched(&signal);
}
fn signal_drop_last_cancelled(subscriptions: &mut Vec<V>) {
    while subscriptions
        .last()
        .is_some_and(|last| matches!(last.read_reference(), V::Unit))
    {
        subscriptions.pop();
    }
}
fn signal_subscribe(source: V, observer: V, context: &mut NativeContext) -> V {
    let source_id = source.node_id().unwrap();
    let number = SIGNAL_SUBSCRIPTION_ORDER.with(|order| {
        order.set(order.get() + 1);
        order.get()
    });
    signal_forget_dropped();
    if !signal_has_subscriber(&source) {
        signal_fields(
            &source,
            vec![
                ("published", V::Int(signal_revision(&source))),
                ("subscriptionOrder", V::Int(number)),
            ],
        );
        if !signal_watched(&source) {
            signal_link_dependencies(&source);
        }
    }
    // Notifications run in the environment of the subscription, not of the
    // publisher, as on the TS target.
    let subscription = V::reference(signal_record(vec![
        ("source", source),
        ("number", V::Int(number)),
        ("observer", observer),
        ("environment", context.environment.clone()),
        // The epoch of the last commit the subscriber has already seen. A
        // publication still notifying when it subscribes skips it.
        ("since", V::Int(SIGNAL_EPOCH.with(Cell::get))),
        // The values that arrived while the observer received the value
        // current at the subscription, or Unit once it has caught up.
        ("missed", V::Unit),
    ]));
    let V::Reference(handle) = &subscription else {
        unreachable!()
    };
    SIGNAL_SUBSCRIBERS.with(|subscribers| {
        subscribers
            .borrow_mut()
            .entry(source_id)
            .or_default()
            .insert(number, Rc::downgrade(handle.0.as_ref().unwrap()));
    });
    let scope = context
        .scopes
        .last_mut()
        .expect("Signal subscription scope");
    signal_drop_last_cancelled(&mut scope.subscriptions);
    // Drop the others only when the list would grow, and leave as much
    // room as is in use, so that this costs little for each subscription.
    if scope.subscriptions.len() == scope.subscriptions.capacity() {
        scope
            .subscriptions
            .retain(|s| !matches!(s.read_reference(), V::Unit));
        scope.subscriptions.reserve(scope.subscriptions.len() + 1);
    }
    scope.subscriptions.push(subscription.clone());
    subscription
}
// Registers the observer before it receives the current value, so an update
// made while it runs is not lost. It receives that update afterwards.
fn signal_start_subscription(
    source: V,
    observer: V,
    context: &mut NativeContext,
    stack: &mut Vec<NativeFrame>,
) -> NativeState {
    let subscription = catch_native(|| {
        let value = signal_current(&source);
        let subscription = signal_subscribe(source, observer, context);
        signal_fields(
            &subscription,
            vec![("missed", V::Array(Shared::new(vec![value])))],
        );
        Ok(subscription)
    });
    match subscription {
        Ok(subscription) => signal_resume_subscription(subscription, Ok(V::Unit), context, stack),
        Err(error) => NativeState::Return(Err(error)),
    }
}
fn signal_resume_subscription(
    subscription: V,
    result: NativeOutcome,
    context: &mut NativeContext,
    stack: &mut Vec<NativeFrame>,
) -> NativeState {
    let plan = result.and_then(|_| {
        // A scope that closed meanwhile has cancelled the subscription.
        if matches!(subscription.read_reference(), V::Unit) {
            return Ok(None);
        }
        let V::Array(missed) = signal_field(&subscription, "missed") else {
            panic!("Rust ABI: Signal subscription")
        };
        let Some((value, rest)) = missed.get().split_first() else {
            signal_fields(&subscription, vec![("missed", V::Unit)]);
            return Ok(None);
        };
        signal_fields(
            &subscription,
            vec![("missed", V::Array(Shared::new(rest.to_vec())))],
        );
        let observer = signal_field(&subscription, "observer");
        context
            .checkpoint()
            .and_then(|_| catch_native(|| Ok(observer.apply(value.clone()))))
            .map(Some)
    });
    match plan {
        Ok(Some(plan)) => {
            stack.push(NativeFrame::SignalSubscribe(subscription));
            NativeState::Evaluate(plan)
        }
        Ok(None) => NativeState::Return(Ok(subscription)),
        Err(error) => {
            signal_unsubscribe(&subscription);
            NativeState::Return(Err(error))
        }
    }
}

// Calculate every staged value before mutating a source. A defective mapper
// leaves all source snapshots unchanged.
fn signal_commit(changes: V, context: &mut NativeContext) -> NativeOutcome {
    let V::Array(changes) = changes else {
        panic!("Rust ABI: SignalChange array")
    };
    let mut staged = Vec::<(V, V)>::new();
    let mut positions = BTreeMap::<usize, usize>::new();
    for change in changes.get() {
        let target = change.field("target");
        let id = target.node_id().unwrap();
        let index = positions.get(&id).copied();
        let value = if change.field("update").boolean() {
            let previous = index.map_or_else(|| signal_current(&target), |i| staged[i].1.clone());
            change.field("value").apply(previous)
        } else {
            change.field("value")
        };
        if let Some(index) = index {
            staged[index].1 = value;
        } else {
            positions.insert(id, staged.len());
            staged.push((target, value));
        }
    }
    context.checkpoint()?;
    let changed = staged
        .iter()
        .map(|(target, _)| target.clone())
        .collect::<Vec<_>>();
    let epoch = SIGNAL_EPOCH.with(Cell::get) + 1;
    for (target, value) in staged {
        signal_fields(
            &target,
            vec![("cached", value), ("revision", V::Int(epoch))],
        );
    }
    if !changed.is_empty() {
        SIGNAL_EPOCH.with(|current| current.set(epoch));
    }
    let mut candidates = signal_subscribed_from(changed);
    for source in &candidates {
        signal_settle(source);
    }
    candidates.retain(|source| {
        let revision = signal_revision(source);
        if matches!(signal_field(source, "published"), V::Int(old) if old == revision) {
            return false;
        }
        signal_fields(source, vec![("published", V::Int(revision))]);
        true
    });
    // The sort is stable, so signals of one depth keep their order.
    candidates.sort_by_key(|source| signal_int(source, "depth"));
    Ok(V::Array(Shared::new(candidates)))
}

struct SignalPublication {
    // Each source with the epoch of the commit that changed it.
    sources: std::collections::VecDeque<(V, i64)>,
    notifications: std::collections::VecDeque<V>,
    current: Option<V>,
    first_error: Option<NativeExit>,
    previous_mask: bool,
}
impl SignalPublication {
    fn resume(
        mut self,
        result: NativeOutcome,
        context: &mut NativeContext,
        stack: &mut Vec<NativeFrame>,
    ) -> NativeState {
        if let Err(error) = result {
            if let Some(subscriber) = self.current.take() {
                signal_unsubscribe(&subscriber);
            }
            if self.first_error.is_none() {
                self.first_error = Some(error);
            }
        }
        self.current = None;
        loop {
            if let Some(notification) = self.notifications.pop_front() {
                let subscriber = notification.index(0);
                if matches!(subscriber.read_reference(), V::Unit) {
                    continue;
                }
                if let V::Array(missed) = signal_field(&subscriber, "missed") {
                    let mut missed = missed.get().to_vec();
                    missed.push(notification.index(1));
                    signal_fields(&subscriber, vec![("missed", V::Array(Shared::new(missed)))]);
                    continue;
                }
                let plan = catch_native(|| {
                    Ok(signal_field(&subscriber, "observer").apply(notification.index(1)))
                });
                let environment = signal_field(&subscriber, "environment");
                self.current = Some(subscriber);
                stack.push(NativeFrame::SignalPublication(self));
                return match plan {
                    Ok(plan) => {
                        let previous = std::mem::replace(&mut context.environment, environment);
                        stack.push(NativeFrame::Environment(previous));
                        NativeState::Evaluate(plan)
                    }
                    Err(error) => NativeState::Return(Err(error)),
                };
            }
            if let Some((source, epoch)) = self.sources.pop_front() {
                let value = signal_current(&source);
                for subscriber in signal_subscribers(&source) {
                    if signal_int(&subscriber, "since") < epoch {
                        self.notifications
                            .push_back(V::Tuple(Shared::new(vec![subscriber, value.clone()])));
                    }
                }
                continue;
            }
            let queued = SIGNAL_TRANSACTIONS.with(|queue| queue.borrow_mut().pop_front());
            let Some(changes) = queued else {
                SIGNAL_PUBLICATION.with(|active| active.set(false));
                context.masked = self.previous_mask;
                return NativeState::Return(self.first_error.map_or(Ok(V::Unit), Err));
            };
            match catch_native(|| signal_commit(changes, context)) {
                Ok(V::Array(sources)) => {
                    let epoch = SIGNAL_EPOCH.with(Cell::get);
                    self.sources
                        .extend(sources.get().iter().map(|source| (source.clone(), epoch)))
                }
                Err(error) => {
                    if self.first_error.is_none() {
                        self.first_error = Some(error);
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
fn signal_transaction(
    changes: V,
    context: &mut NativeContext,
    stack: &mut Vec<NativeFrame>,
) -> NativeState {
    if let Err(error) = context.checkpoint() {
        return NativeState::Return(Err(error));
    }
    if SIGNAL_PUBLICATION.with(Cell::get) {
        SIGNAL_TRANSACTIONS.with(|queue| queue.borrow_mut().push_back(changes));
        return NativeState::Return(Ok(V::Unit));
    }
    match catch_native(|| signal_commit(changes, context)) {
        Ok(V::Array(sources)) => {
            let previous_mask = std::mem::replace(&mut context.masked, true);
            SIGNAL_PUBLICATION.with(|active| active.set(true));
            SignalPublication {
                sources: {
                    let epoch = SIGNAL_EPOCH.with(Cell::get);
                    sources
                        .get()
                        .iter()
                        .map(|source| (source.clone(), epoch))
                        .collect()
                },
                notifications: std::collections::VecDeque::new(),
                current: None,
                first_error: None,
                previous_mask,
            }
            .resume(Ok(V::Unit), context, stack)
        }
        Err(error) => NativeState::Return(Err(error)),
        _ => unreachable!(),
    }
}

pub fn native_signal_operation(name: &str, mut args: Vec<V>) -> V {
    match name {
        "std/signal::make" => V::leaf(args, |c, _| {
            Ok(signal_node(SIGNAL_SOURCE, V::Unit, vec![], c[0].clone()))
        }),
        "std/signal::read" => V::leaf(args, |c, _| Ok(signal_current(&c[0]))),
        "std/signal::set" | "std/signal::update" => {
            let change = native_signal_operation(
                if name.ends_with("::set") {
                    "std/signal::planSet"
                } else {
                    "std/signal::planUpdate"
                },
                args,
            );
            V::effect(
                Instruction::SignalTransaction,
                vec![V::Array(Shared::new(vec![change]))],
            )
        }
        "std/signal::planSet" | "std/signal::planUpdate" => signal_record(vec![
            ("target", args.remove(1)),
            ("value", args.remove(0)),
            ("update", V::Bool(name.ends_with("::planUpdate"))),
        ]),
        "std/signal::transaction" => V::effect(Instruction::SignalTransaction, args),
        "std/signal::subscribe" => V::effect(Instruction::SignalSubscribe, args),
        "std/signal::unsubscribe" => V::leaf(args, |c, context| {
            signal_unsubscribe(&c[0]);
            for scope in &mut context.scopes {
                signal_drop_last_cancelled(&mut scope.subscriptions);
            }
            Ok(V::Unit)
        }),
        "std/signal::constant" => signal_node(SIGNAL_CONSTANT, V::Unit, vec![], args.remove(0)),
        "std/signal::map" | "std/signal::combine" | "std/signal::apply" => {
            let kind = match name {
                "std/signal::map" => SIGNAL_MAP,
                "std/signal::combine" => SIGNAL_COMBINE,
                _ => SIGNAL_APPLY,
            };
            let mapper = if kind == SIGNAL_APPLY {
                V::Unit
            } else {
                args.remove(0)
            };
            signal_node(kind, mapper, args, V::Unit)
        }
        "std/signal::distinct" | "std/signal::switchMap" => {
            let mapper = args.remove(0);
            let source = args.remove(0);
            let revision = signal_revision(&source);
            let mut dependencies = vec![source.clone()];
            let kind = if name.ends_with("::distinct") {
                SIGNAL_DISTINCT
            } else {
                SIGNAL_SWITCH
            };
            let value = if kind == SIGNAL_DISTINCT {
                signal_current(&source)
            } else {
                let inner = mapper.apply(signal_current(&source));
                dependencies.push(inner.clone());
                signal_current(&inner)
            };
            let inner_revision = if kind == SIGNAL_SWITCH {
                signal_revision(&dependencies[1])
            } else {
                0
            };
            let signal = signal_node(kind, mapper, dependencies, value);
            signal_fields(
                &signal,
                vec![
                    ("sourceRevision", V::Int(revision)),
                    ("innerRevision", V::Int(inner_revision)),
                    ("epoch", V::Int(SIGNAL_EPOCH.with(Cell::get))),
                ],
            );
            signal
        }
        _ => panic!("Rust ABI: unsupported Signal operation {name}"),
    }
}
pub fn native_signal_dictionary() -> V {
    V::dict(vec![
        (
            "map",
            V::fun(vec![], |_, mapper| {
                V::fun(vec![mapper], |c, source| {
                    native_signal_operation("std/signal::map", vec![c[0].clone(), source])
                })
            }),
        ),
        (
            "pure",
            V::fun(vec![], |_, value| {
                native_signal_operation("std/signal::constant", vec![value])
            }),
        ),
        (
            "apply",
            V::fun(vec![], |_, functions| {
                V::fun(vec![functions], |c, values| {
                    native_signal_operation("std/signal::apply", vec![c[0].clone(), values])
                })
            }),
        ),
    ])
}

#[cfg(test)]
fn signal_registries_are_empty() -> bool {
    SIGNAL_REGISTRY_LIMIT.with(|limit| limit.set(0));
    signal_forget_dropped();
    SIGNAL_SUBSCRIBERS.with(|own| own.borrow().is_empty())
        && SIGNAL_DEPENDENTS.with(|own| own.borrow().is_empty())
}

#[cfg(test)]
mod signal_tests {
    use super::*;

    fn make(value: i64) -> V {
        signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(value))
    }
    fn changes(changes: Vec<V>) -> V {
        V::Array(Shared::new(changes))
    }
    fn set(value: V, target: V) -> V {
        native_signal_operation("std/signal::planSet", vec![value, target])
    }
    fn transaction(values: Vec<V>) -> V {
        native_signal_operation("std/signal::transaction", vec![changes(values)])
    }
    fn then(first: V, second: V) -> V {
        V::bind(first, V::fun(vec![second], |c, _| c[0].clone()))
    }
    fn observer(log: V) -> V {
        V::fun(vec![log], |c, value| {
            V::leaf(vec![c[0].clone(), value], |c, _| {
                let V::Array(values) = c[0].read_reference() else {
                    panic!()
                };
                let mut values = values.get().clone();
                values.push(c[1].clone());
                c[0].write_reference(changes(values));
                Ok(V::Unit)
            })
        })
    }
    fn subscribe(observer: V, source: V) -> V {
        native_signal_operation("std/signal::subscribe", vec![observer, source])
    }
    fn clean() {
        assert!(signal_registries_are_empty());
        assert!(!SIGNAL_PUBLICATION.with(Cell::get));
        assert!(SIGNAL_TRANSACTIONS.with(|q| q.borrow().is_empty()));
        clear_dictionaries();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn diamond_settles_once_and_stages_repeated_updates_in_order() {
        enable_cycle_collection();
        let source = make(1);
        let calls = V::reference(V::Int(0));
        let mapper = V::fun(vec![calls.clone()], |c, v| {
            c[0].write_reference(binary("+", c[0].read_reference(), V::Int(1)));
            v
        });
        let left = native_signal_operation("std/signal::map", vec![mapper.clone(), source.clone()]);
        let right = native_signal_operation("std/signal::map", vec![mapper, source.clone()]);
        let sum = native_signal_operation(
            "std/signal::combine",
            vec![
                V::fun(vec![], |_, left| {
                    V::fun(vec![left], |c, right| binary("+", c[0].clone(), right))
                }),
                left.clone(),
                right.clone(),
            ],
        );
        let log = V::reference(changes(vec![]));
        let increment = V::fun(vec![], |_, value| binary("+", value, V::Int(1)));
        let plan = then(
            subscribe(observer(log.clone()), sum.clone()),
            transaction(vec![
                set(V::Int(5), source.clone()),
                native_signal_operation(
                    "std/signal::planUpdate",
                    vec![increment.clone(), source.clone()],
                ),
                native_signal_operation("std/signal::planUpdate", vec![increment, source.clone()]),
            ]),
        );
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert_eq!(log.read_reference().render(), "[2, 14]");
        assert_eq!(calls.read_reference().render(), "4");
        assert_eq!(signal_current(&sum).render(), "14");
        drop((source, left, right, sum, calls, log, context));
        clean();
    }

    #[test]
    fn signals_that_join_many_times_are_evaluated_once_and_keep_changes_beside_them() {
        enable_cycle_collection();
        let source = make(1);
        let beside = make(0);
        let calls = V::reference(V::Int(0));
        let mut joined = source.clone();
        for _ in 0..100 {
            let mapper = V::fun(vec![calls.clone()], |c, left| {
                c[0].write_reference(binary("+", c[0].read_reference(), V::Int(1)));
                V::fun(vec![left], |c, _| c[0].clone())
            });
            joined = native_signal_operation(
                "std/signal::combine",
                vec![mapper, joined.clone(), joined],
            );
        }
        let sum = native_signal_operation(
            "std/signal::combine",
            vec![
                V::fun(vec![], |_, left| {
                    V::fun(vec![left], |c, right| binary("+", c[0].clone(), right))
                }),
                joined,
                beside.clone(),
            ],
        );
        let log = V::reference(changes(vec![]));
        let plan = then(
            subscribe(observer(log.clone()), sum.clone()),
            then(
                transaction(vec![set(V::Int(20), source.clone())]),
                transaction(vec![set(V::Int(300), beside.clone())]),
            ),
        );
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert_eq!(log.read_reference().render(), "[1, 20, 320]");
        // Once for each value of the source, and once more for the change
        // beside it.
        assert_eq!(calls.read_reference().render(), "300");
        drop((source, beside, sum, calls, log, context));
        clean();
    }

    #[test]
    fn signals_derived_to_any_depth_settle_in_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                enable_cycle_collection();
                let count = 20_000;
                for kind in ["map", "distinct", "switchMap"] {
                    let source = make(0);
                    let mut last = source.clone();
                    for _ in 0..count {
                        let mapper = match kind {
                            "map" => V::fun(vec![], |_, value| binary("+", value, V::Int(1))),
                            "distinct" => V::fun(vec![], |_, left| {
                                V::fun(vec![left], |c, right| binary("==", c[0].clone(), right))
                            }),
                            _ => V::fun(vec![last.clone()], |c, _| c[0].clone()),
                        };
                        let upstream = if kind == "switchMap" {
                            source.clone()
                        } else {
                            last
                        };
                        last = native_signal_operation(
                            &format!("std/signal::{kind}"),
                            vec![mapper, upstream],
                        );
                    }
                    let added = if kind == "map" { count } else { 0 };
                    let log = V::reference(changes(vec![]));
                    let plan = then(
                        subscribe(observer(log.clone()), last.clone()),
                        transaction(vec![set(V::Int(5), source.clone())]),
                    );
                    let mut context = NativeContext::default();
                    assert!(matches!(context.root(plan), Ok(V::Unit)));
                    let expected = format!("[{added}, {}]", added + 5);
                    assert_eq!(log.read_reference().render(), expected);
                    drop((source, last, log, context));
                }
                clean();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    // The observer of `first` subscribes to `second` while the transaction
    // that set both still notifies. The new subscription starts from 1, so
    // the pending notification of 1 must not reach it.
    #[test]
    fn a_subscription_made_during_a_publication_skips_that_commit() {
        enable_cycle_collection();
        let first = make(0);
        let second = make(0);
        let log = V::reference(changes(vec![]));
        let unit = || V::leaf(vec![], |_, _| Ok(V::Unit));
        let late = V::fun(vec![second.clone(), log.clone()], |c, value| {
            if matches!(value, V::Int(1)) {
                then(
                    subscribe(observer(c[1].clone()), c[0].clone()),
                    V::leaf(vec![], |_, _| Ok(V::Unit)),
                )
            } else {
                V::leaf(vec![], |_, _| Ok(V::Unit))
            }
        });
        let ignore = V::fun(vec![], |_, _| V::leaf(vec![], |_, _| Ok(V::Unit)));
        let plan = then(
            subscribe(late, first.clone()),
            then(
                subscribe(ignore, second.clone()),
                then(
                    transaction(vec![
                        set(V::Int(1), first.clone()),
                        set(V::Int(1), second.clone()),
                    ]),
                    then(transaction(vec![set(V::Int(2), second.clone())]), unit()),
                ),
            ),
        );
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert_eq!(log.read_reference().render(), "[1, 2]");
        drop((first, second, log, context));
        clean();
    }

    #[test]
    fn observer_transactions_are_fifo_and_never_reenter() {
        enable_cycle_collection();
        let source = make(0);
        let log = V::reference(changes(vec![]));
        let active = V::reference(V::Bool(false));
        let callback = V::fun(
            vec![source.clone(), log.clone(), active.clone()],
            |c, value| {
                let begin = V::leaf(vec![c[1].clone(), c[2].clone(), value.clone()], |c, _| {
                    assert!(!c[1].read_reference().boolean());
                    c[1].write_reference(V::Bool(true));
                    let V::Array(values) = c[0].read_reference() else {
                        panic!()
                    };
                    let mut values = values.get().clone();
                    values.push(c[2].clone());
                    c[0].write_reference(changes(values));
                    Ok(V::Unit)
                });
                let V::Int(value) = value else { panic!() };
                let updates = if (1..3).contains(&value) {
                    transaction(vec![set(V::Int(value + 1), c[0].clone())])
                } else {
                    native_operation("std/effect::succeed", vec![V::Unit])
                };
                then(
                    begin,
                    then(
                        updates,
                        V::leaf(vec![c[2].clone()], |c, _| {
                            c[0].write_reference(V::Bool(false));
                            Ok(V::Unit)
                        }),
                    ),
                )
            },
        );
        let mut context = NativeContext::default();
        assert!(matches!(
            context.root(then(
                subscribe(callback, source.clone()),
                transaction(vec![set(V::Int(1), source.clone())])
            )),
            Ok(V::Unit)
        ));
        assert_eq!(log.read_reference().render(), "[0, 1, 2, 3]");
        assert!(!active.read_reference().boolean());
        drop((source, log, active, context));
        clean();
    }

    #[test]
    fn switch_releases_old_inner_and_distinct_uses_selected_equality() {
        enable_cycle_collection();
        let old = make(10);
        let new = make(20);
        let outer = make(0);
        let selected = native_signal_operation(
            "std/signal::switchMap",
            vec![
                V::fun(vec![old.clone(), new.clone()], |c, value| {
                    if value.render() == "0" {
                        c[0].clone()
                    } else {
                        c[1].clone()
                    }
                }),
                outer.clone(),
            ],
        );
        let equal = V::fun(vec![], |_, left| {
            V::fun(vec![left], |c, right| {
                V::Bool(c[0].render().len() == right.render().len())
            })
        });
        let distinct =
            native_signal_operation("std/signal::distinct", vec![equal, selected.clone()]);
        let log = V::reference(changes(vec![]));
        let mut context = NativeContext::default();
        let plan = then(
            subscribe(observer(log.clone()), distinct.clone()),
            then(
                transaction(vec![
                    set(V::Int(1), outer.clone()),
                    set(V::Int(30), old.clone()),
                    set(V::Int(21), new.clone()),
                ]),
                then(
                    transaction(vec![set(V::Int(100), old.clone())]),
                    transaction(vec![set(V::Int(200), new.clone())]),
                ),
            ),
        );
        assert!(matches!(context.root(plan), Ok(V::Unit)));
        assert_eq!(log.read_reference().render(), "[10, 200]");
        assert_eq!(signal_current(&selected).render(), "200");
        drop((old, new, outer, selected, distinct, log, context));
        clean();

        let outer = make(0);
        let selected = native_signal_operation(
            "std/signal::switchMap",
            vec![
                V::fun(vec![], |_, value| {
                    make(match value {
                        V::Int(v) => v,
                        _ => panic!(),
                    })
                }),
                outer.clone(),
            ],
        );
        signal_current(&selected);
        let baseline = LIVE.with(Cell::get);
        for i in 1..1000 {
            signal_fields(&outer, vec![("cached", V::Int(i)), ("revision", V::Int(i))]);
            SIGNAL_EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
            signal_current(&selected);
            assert_eq!(LIVE.with(Cell::get), baseline);
        }
        drop((outer, selected));
        clean();
    }

    #[test]
    fn unsubscribe_and_scope_outcomes_release_observers_and_bound_storage() {
        enable_cycle_collection();
        for outcome in 0..4 {
            let source = make(0);
            let captured = V::text("observer capture");
            let weak = match &captured {
                V::Text(v) => Rc::downgrade(v.0.as_ref().unwrap()),
                _ => unreachable!(),
            };
            let callback = V::fun(vec![captured], |_, _| {
                native_operation("std/effect::succeed", vec![V::Unit])
            });
            let terminal = V::leaf(
                vec![],
                match outcome {
                    0 => |_, _| Ok(V::Unit),
                    1 => |_, _| Err(NativeExit::failure(V::Int(1))),
                    2 => |_, _| panic!("observer scope defect"),
                    _ => |_, context| {
                        context.cancelled = true;
                        context.checkpoint().map(|_| V::Unit)
                    },
                },
            );
            let plan = then(subscribe(callback, source.clone()), terminal);
            let mut context = NativeContext::default();
            let result = context.root(plan);
            assert_eq!(result.is_ok(), outcome == 0);
            assert!(weak.upgrade().is_none());
            assert!(signal_registries_are_empty());
            drop((result, source, context));
            clean();
        }
        let source = make(0);
        let mut context = NativeContext::default();
        context.scopes.push(NativeScope::default());
        let before = LIVE.with(Cell::get);
        for _ in 0..2000 {
            let subscription = signal_subscribe(
                source.clone(),
                V::fun(vec![], |_, _| {
                    native_operation("std/effect::succeed", vec![V::Unit])
                }),
                &mut context,
            );
            signal_unsubscribe(&subscription);
            signal_unsubscribe(&subscription);
            assert!(LIVE.with(Cell::get) <= before + 3);
            assert!(context.scopes[0].subscriptions.len() <= 1);
        }
        drop((source, context));
        clean();
    }

    #[test]
    fn defective_staging_is_atomic_and_defective_observer_does_not_skip_others() {
        enable_cycle_collection();
        let source = make(0);
        let plan = transaction(vec![
            set(V::Int(1), source.clone()),
            native_signal_operation(
                "std/signal::planUpdate",
                vec![
                    V::fun(vec![], |_, _| panic!("staging defect")),
                    source.clone(),
                ],
            ),
        ]);
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan), Err(NativeExit::Defect(_))));
        assert_eq!(signal_current(&source).render(), "0");
        let log = V::reference(changes(vec![]));
        let bad = V::fun(vec![source.clone()], |c, value| {
            if value.render() == "0" {
                return native_operation("std/effect::succeed", vec![V::Unit]);
            }
            then(
                transaction(vec![set(V::Int(2), c[0].clone())]),
                V::leaf(vec![], |_, _| panic!("observer defect")),
            )
        });
        let plan = then(
            subscribe(bad, source.clone()),
            then(
                subscribe(observer(log.clone()), source.clone()),
                transaction(vec![set(V::Int(1), source.clone())]),
            ),
        );
        assert!(matches!(context.root(plan), Err(NativeExit::Defect(_))));
        assert_eq!(log.read_reference().render(), "[0, 1, 2]");
        drop((source, log, context));
        clean();
    }
}

#[cfg(test)]
mod signal_lifetime_tests {
    use super::*;

    #[test]
    fn many_subscribers_release_captures_and_registry_entries_on_unsubscribe() {
        enable_cycle_collection();
        let source = signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(0));
        let mut context = NativeContext::default();
        context.scopes.push(NativeScope::default());
        let baseline = LIVE.with(Cell::get);
        for _round in 0..3 {
            let allocations = ALLOCATIONS.with(Cell::get);
            PEAK.with(|peak| peak.set(baseline));
            let mut subscriptions = Vec::new();
            for _ in 0..1024 {
                let observer = V::fun(vec![V::text("capture")], |_, _| {
                    native_operation("std/effect::succeed", vec![V::Unit])
                });
                subscriptions.push(signal_subscribe(source.clone(), observer, &mut context));
            }
            assert_eq!(
                SIGNAL_SUBSCRIBERS.with(|s| s.borrow().values().map(BTreeMap::len).sum::<usize>()),
                1024
            );
            assert!(ALLOCATIONS.with(Cell::get) - allocations <= 4097);
            assert!(PEAK.with(Cell::get) <= baseline + 4098);
            assert!(LIVE.with(Cell::get) <= baseline + 4096);
            for subscription in &subscriptions {
                signal_unsubscribe(subscription);
            }
            assert!(signal_registries_are_empty());
            assert_eq!(LIVE.with(Cell::get), baseline + 1024);
            drop(subscriptions);
            context.scopes[0].subscriptions.clear();
            assert_eq!(LIVE.with(Cell::get), baseline);
        }
        drop((context, source));
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn cancellation_before_commit_preserves_sources() {
        enable_cycle_collection();
        let source = signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(0));
        let changes = V::Array(Shared::new(vec![native_signal_operation(
            "std/signal::planSet",
            vec![V::Int(1), source.clone()],
        )]));
        let mut context = NativeContext {
            cancelled: true,
            ..NativeContext::default()
        };
        assert!(matches!(
            signal_commit(changes, &mut context),
            Err(NativeExit::Cancelled)
        ));
        assert_eq!(signal_current(&source).render(), "0");
        drop((context, source));
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}

#[cfg(test)]
mod signal_publication_order_tests {
    use super::*;

    #[test]
    fn removing_one_observer_preserves_the_sources_publication_order() {
        enable_cycle_collection();
        let first = signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(0));
        let second = signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(0));
        let mut context = NativeContext::default();
        context.scopes.push(NativeScope::default());
        let observer = || {
            V::fun(vec![], |_, _| {
                native_operation("std/effect::succeed", vec![V::Unit])
            })
        };
        let removed = signal_subscribe(first.clone(), observer(), &mut context);
        signal_subscribe(second.clone(), observer(), &mut context);
        signal_subscribe(first.clone(), observer(), &mut context);
        signal_unsubscribe(&removed);
        let changes = V::Array(Shared::new(vec![
            native_signal_operation("std/signal::planSet", vec![V::Int(1), first.clone()]),
            native_signal_operation("std/signal::planSet", vec![V::Int(1), second.clone()]),
        ]));
        let V::Array(sources) = signal_commit(changes, &mut context).unwrap_or_else(|_| panic!())
        else {
            panic!()
        };
        assert_eq!(sources.get()[0].node_id(), first.node_id());
        assert_eq!(sources.get()[1].node_id(), second.node_id());
        for scope in &context.scopes {
            for subscription in &scope.subscriptions {
                signal_unsubscribe(subscription);
            }
        }
        drop((first, second, removed, context, sources));
        assert!(signal_registries_are_empty());
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    fn links(signals: &[&V]) -> Vec<usize> {
        SIGNAL_DEPENDENTS.with(|dependents| {
            let dependents = dependents.borrow();
            signals
                .iter()
                .map(|signal| dependents.get(&signal_id(signal)).map_or(0, BTreeMap::len))
                .collect()
        })
    }

    #[test]
    fn a_signal_leads_only_to_what_is_observed() {
        enable_cycle_collection();
        let make = |value| signal_node(SIGNAL_SOURCE, V::Unit, vec![], V::Int(value));
        let commit = |value: V, target: &V, context: &mut NativeContext| {
            let changes = V::Array(Shared::new(vec![native_signal_operation(
                "std/signal::planSet",
                vec![value, target.clone()],
            )]));
            let V::Array(sources) = signal_commit(changes, context).unwrap_or_else(|_| panic!())
            else {
                panic!()
            };
            sources.get().len()
        };
        let (left, right, choice) = (make(1), make(10), make(0));
        let select = V::fun(vec![left.clone(), right.clone()], |captures, value| {
            captures[usize::from(value.render() != "0")].clone()
        });
        let switched = signal_node(
            SIGNAL_SWITCH,
            select,
            vec![choice.clone(), left.clone()],
            V::Unit,
        );
        let derived = signal_node(
            SIGNAL_MAP,
            V::fun(vec![], |_, value| value),
            vec![switched.clone()],
            V::Unit,
        );
        let mut context = NativeContext::default();
        context.scopes.push(NativeScope::default());
        let observer = || {
            V::fun(vec![], |_, _| {
                native_operation("std/effect::succeed", vec![V::Unit])
            })
        };
        let first = signal_subscribe(derived.clone(), observer(), &mut context);
        let second = signal_subscribe(derived.clone(), observer(), &mut context);
        assert_eq!(links(&[&choice, &left, &right, &switched]), [1, 1, 0, 1]);
        assert_eq!(commit(V::Int(11), &right, &mut context), 0);
        assert_eq!(commit(V::Int(1), &choice, &mut context), 1);
        assert_eq!(links(&[&choice, &left, &right, &switched]), [1, 0, 1, 1]);
        assert_eq!(commit(V::Int(2), &left, &mut context), 0);
        assert_eq!(commit(V::Int(12), &right, &mut context), 1);
        assert_eq!(signal_current(&derived).render(), "12");
        signal_unsubscribe(&first);
        assert_eq!(links(&[&choice, &left, &right, &switched]), [1, 0, 1, 1]);
        signal_unsubscribe(&second);
        assert!(SIGNAL_DEPENDENTS.with(|own| own.borrow().is_empty()));
        // Dropped without `unsubscribe`, then forgotten.
        signal_subscribe(derived.clone(), observer(), &mut context);
        drop((first, second, context, derived, switched));
        drop((left, right, choice));
        assert!(signal_registries_are_empty());
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
