// Trial deletion for the mutable native slice. Pure programs keep ordinary Rc
// costs: the registry is enabled before their first allocation only when the
// checked module uses Ref, Fiber or Deferred. Cycles cross their mutable edges;
// lifted local recursion has no cyclic edges; opaque foreign captures remain
// unsupported.
thread_local! {
    static CYCLE_TRACKING: Cell<bool> = const { Cell::new(false) };
    // The payload bytes of the live values, counted only while tracking.
    static LIVE_BYTES: Cell<usize> = const { Cell::new(0) };
    static NODES: RefCell<BTreeMap<usize, Weak<dyn TraceNode>>> = const { RefCell::new(BTreeMap::new()) };
}

pub trait TraceValue {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str>;
    fn sever_reference(&self) -> Option<V> {
        None
    }
    /// The bytes of a buffer that the value owns, when it can be large. The
    /// answer must stay the same while the value lives.
    fn payload_bytes(&self) -> usize {
        0
    }
}
trait TraceNode {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str>;
    fn sever_reference(&self) -> Option<V>;
}
impl<T: TraceValue> TraceNode for Node<T> {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        self.value.edges(visit)
    }
    fn sever_reference(&self) -> Option<V> {
        self.value.sever_reference()
    }
}
impl TraceValue for String {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
    fn payload_bytes(&self) -> usize {
        self.capacity()
    }
}
impl TraceValue for Vec<u8> {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
    fn payload_bytes(&self) -> usize {
        self.capacity()
    }
}
impl TraceValue for Vec<V> {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        self.iter().for_each(visit);
        Ok(())
    }
    fn payload_bytes(&self) -> usize {
        self.capacity() * size_of::<V>()
    }
}
impl TraceValue for Fields {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        self.values().for_each(visit);
        Ok(())
    }
}
impl TraceValue for (&'static str, V) {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        visit(&self.1);
        Ok(())
    }
}
impl TraceValue for ListCell {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        visit(&self.head);
        visit(&self.tail);
        Ok(())
    }
}
impl TraceValue for Function {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        self.captures.iter().for_each(visit);
        Ok(())
    }
}
impl TraceValue for RefCell<V> {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        // Even an immutable outstanding borrow defers the entire collection.
        // No edge is severed until every node has passed this preflight.
        let value = self.try_borrow_mut().map_err(|_| "borrowed native Ref")?;
        visit(&value);
        Ok(())
    }
    fn sever_reference(&self) -> Option<V> {
        Some(self.replace(V::Unit))
    }
}
impl TraceValue for EffectPlan {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        self.captures.edges(visit)
    }
}
impl V {
    pub fn node_id(&self) -> Option<usize> {
        Some(match self {
            Self::Unit
            | Self::Int(_)
            | Self::Byte(_)
            | Self::Float(_)
            | Self::Bool(_)
            | Self::Char(_)
            | Self::ListEmpty => return None,
            Self::Text(v) => v.id(),
            Self::BigInt(v) => v.id(),
            Self::Decimal(v) => v.id(),
            Self::DecimalContext(v) => v.id(),
            Self::Regex(v) => v.id(),
            Self::Bytes(v) => v.id(),
            Self::File(v) => v.id(),
            Self::ChildProcess(v) => v.id(),
            Self::PathResource(v) => v.id(),
            Self::Tuple(v) | Self::Array(v) => v.id(),
            Self::Map(v) | Self::Set(v) => v.id(),
            Self::MapIndex(v) => v.id(),
            Self::MapEntry(v) => v.id(),
            Self::List(v) => v.id(),
            Self::Record(v) | Self::Dict(v) => v.id(),
            Self::HtmlStyleRecord(v) => v.id(),
            Self::Adt(v) => v.id(),
            Self::Fun(v) => v.id(),
            Self::Reference(v) => v.id(),
            Self::Effect(v) => v.id(),
            Self::Fiber(v) => v.id(),
            Self::Deferred(v) => v.id(),
            Self::Queue(v) => v.id(),
            Self::Semaphore(v) => v.id(),
            Self::Permit(v) => v.id(),
            Self::HostObject(v) => v.id(),
        })
    }
    pub fn reference(value: V) -> V {
        assert!(
            CYCLE_TRACKING.with(Cell::get),
            "Ref requires a tracked heap"
        );
        V::Reference(Shared::new(RefCell::new(value)))
    }
    pub fn read_reference(&self) -> V {
        let Self::Reference(value) = self else {
            panic!("Rust ABI: expected Ref")
        };
        value.get().borrow().clone()
    }
    pub fn write_reference(&self, value: V) {
        let Self::Reference(slot) = self else {
            panic!("Rust ABI: expected Ref")
        };
        let old = slot.get().replace(value);
        drop(old); // Release the borrow before destroying any previous value.
    }
}
pub fn enable_cycle_collection() {
    if CYCLE_TRACKING.with(Cell::get) {
        return;
    }
    assert_eq!(LIVE.with(Cell::get), 0, "enable tracing before allocation");
    DROP_QUEUE.with(|_| {});
    DRAINING.with(|_| {});
    LIVE.with(|_| {});
    CYCLE_TRACKING.with(|tracking| tracking.set(true));
    NODES.with(|_| {});
}

#[derive(Default, Debug)]
pub struct CycleCollection {
    scanned: usize,
    pub reclaimed: usize,
}
pub fn collect_cycles() -> Result<CycleCollection, &'static str> {
    if !CYCLE_TRACKING.with(Cell::get) {
        return Ok(CycleCollection::default());
    }
    // Weak registry entries cannot keep a user value alive. Each snapshot has
    // exactly one temporary strong owner per node, deducted below.
    let nodes: Vec<_> = NODES.with(|registry| {
        registry
            .borrow()
            .iter()
            .filter_map(|(id, weak)| weak.upgrade().map(|n| (*id, n)))
            .collect()
    });
    let indices: BTreeMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    let mut incoming = vec![0usize; nodes.len()];
    let mut outgoing = vec![Vec::new(); nodes.len()];
    for (i, (_, node)) in nodes.iter().enumerate() {
        let mut missing = false;
        node.edges(&mut |value| {
            if let Some(id) = value.node_id() {
                if let Some(target) = indices.get(&id) {
                    incoming[*target] += 1;
                    outgoing[i].push(*target);
                } else {
                    missing = true;
                }
            }
        })?;
        if missing {
            return Err("untracked native value edge");
        }
    }
    let mut work = Vec::new();
    for (i, (_, node)) in nodes.iter().enumerate() {
        let roots = Rc::strong_count(node)
            .checked_sub(1 + incoming[i])
            .ok_or("native ownership invariant")?;
        if roots > 0 {
            work.push(i);
        }
    }
    let mut reachable = vec![false; nodes.len()];
    while let Some(i) = work.pop() {
        if !std::mem::replace(&mut reachable[i], true) {
            work.extend(outgoing[i].iter().copied());
        }
    }
    let before = LIVE.with(Cell::get);
    let mut severed = Vec::new();
    for (i, (_, node)) in nodes.iter().enumerate() {
        if !reachable[i] {
            if let Some(value) = node.sever_reference() {
                severed.push(value);
            }
        }
    }
    let scanned = nodes.len();
    // Collector reclamation never calls language finalizers. Those belong to
    // Effect scopes, which remain ordinary external roots during cleanup.
    drop(severed);
    drop(nodes);
    Ok(CycleCollection {
        scanned,
        reclaimed: before - LIVE.with(Cell::get),
    })
}

// A collection looks at every live value, so a running program collects again
// only once its values have doubled since the last one, in number or in bytes.
// The total work then follows how much the program makes, not how long it keeps
// it. Unreachable cycles never outgrow what the last collection kept, or these
// minimums.
const MINIMUM_COLLECTED_VALUES: usize = 1024;
const MINIMUM_COLLECTED_BYTES: usize = 16 * 1024 * 1024;
thread_local! {
    static NEXT_COLLECTION: Cell<(usize, usize)> =
        const { Cell::new((MINIMUM_COLLECTED_VALUES, MINIMUM_COLLECTED_BYTES)) };
}

pub fn collect_grown_cycles() -> Result<CycleCollection, &'static str> {
    let (values, bytes) = NEXT_COLLECTION.with(Cell::get);
    if LIVE.with(Cell::get) < values && LIVE_BYTES.with(Cell::get) < bytes {
        return Ok(CycleCollection::default());
    }
    let collection = collect_cycles()?;
    let twice = |kept: usize| kept.saturating_mul(2);
    NEXT_COLLECTION.with(|next| {
        next.set((
            MINIMUM_COLLECTED_VALUES.max(twice(LIVE.with(Cell::get))),
            MINIMUM_COLLECTED_BYTES.max(twice(LIVE_BYTES.with(Cell::get))),
        ));
    });
    Ok(collection)
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    fn unreachable_cycle() {
        let cell = V::reference(V::Unit);
        cell.write_reference(V::fun(vec![cell.clone()], |c, _| c[0].clone()));
    }
    #[test]
    fn a_heap_that_does_not_grow_is_not_scanned_again() {
        enable_cycle_collection();
        let kept: Vec<_> = (0..5000).map(|_| V::reference(V::Unit)).collect();
        let scanned: usize = (0..10_000)
            .map(|_| collect_grown_cycles().unwrap().scanned)
            .sum();
        assert_eq!(scanned, 5000);
        drop(kept);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn cycles_that_hold_large_payloads_are_collected_by_their_bytes() {
        enable_cycle_collection();
        const MIB: usize = 1024 * 1024;
        type Payload = fn() -> V;
        let payloads: [Payload; 3] = [
            || V::Text(Shared::new("x".repeat(MIB))),
            || V::Bytes(Shared::new(vec![0; MIB])),
            || V::Array(Shared::new(vec![V::Int(0); MIB / size_of::<V>()])),
        ];
        for payload in payloads {
            // The kept values alone would allow thousands of cycles.
            let kept: Vec<_> = (0..5000).map(|_| V::reference(V::Unit)).collect();
            let mut peak = 0;
            for _ in 0..200 {
                let cell = V::reference(V::Unit);
                cell.write_reference(V::fun(vec![cell.clone(), payload()], |c, _| c[0].clone()));
                drop(cell);
                peak = peak.max(LIVE_BYTES.with(Cell::get));
                collect_grown_cycles().unwrap();
            }
            assert!(peak <= MINIMUM_COLLECTED_BYTES + MIB, "{peak}");
            drop(kept);
            collect_cycles().unwrap();
            assert_eq!(LIVE_BYTES.with(Cell::get), 0);
        }
    }
    #[test]
    fn a_program_that_keeps_making_cycles_stays_within_a_bounded_heap() {
        enable_cycle_collection();
        for kept in [0, 5000] {
            let kept: Vec<_> = (0..kept).map(|_| V::reference(V::Unit)).collect();
            let limit = MINIMUM_COLLECTED_VALUES.max(kept.len() * 2) + 2;
            let (mut peak, mut scanned) = (0, 0);
            for _ in 0..50_000 {
                unreachable_cycle();
                peak = peak.max(LIVE.with(Cell::get));
                scanned += collect_grown_cycles().unwrap().scanned;
            }
            assert!(peak <= limit, "{peak} live values, limit {limit}");
            // 100,000 values were made. Each scan reclaims about half of them.
            assert!(scanned < 300_000, "{scanned}");
        }
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn global_roots_retain_cycles_until_the_program_releases_them() {
        enable_cycle_collection();
        let cell = V::reference(V::Unit);
        let callback = V::fun(vec![cell.clone()], |c, _| c[0].clone());
        cell.write_reference(callback);
        set_global(0, cell);
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert!(matches!(get_global(0).read_reference(), V::Fun(_)));
        clear_globals();
        assert_eq!(collect_cycles().unwrap().reclaimed, 2);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn rooted_callbacks_keep_cycles_and_duplicate_edges_alive() {
        enable_cycle_collection();
        let cell = V::reference(V::Unit);
        let tail = V::Array(Shared::new(vec![V::Int(42)]));
        let callback = V::fun(vec![cell.clone(), cell.clone(), tail.clone()], |c, _| {
            c[2].clone()
        });
        cell.write_reference(callback.clone());
        drop(cell);
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        assert_eq!(callback.apply(V::Unit).index(0).render(), "42");
        let alias = callback.clone();
        drop(callback);
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        drop(alias);
        assert_eq!(collect_cycles().unwrap().reclaimed, 2);
        assert_eq!(tail.index(0).render(), "42");
        drop(tail);
        assert_eq!(LIVE.with(Cell::get), 0);
        assert!(NODES.with(|nodes| nodes.borrow().is_empty()));
    }
    #[test]
    fn borrowed_references_defer_collection_without_partial_reclamation() {
        enable_cycle_collection();
        let rooted = V::reference(V::Unit);
        let garbage = V::reference(V::Unit);
        garbage.write_reference(garbage.clone());
        drop(garbage);
        let V::Reference(value) = &rooted else {
            unreachable!()
        };
        let guard = value.get().borrow();
        assert!(collect_cycles().is_err());
        assert_eq!(LIVE.with(Cell::get), 2);
        drop(guard);
        assert_eq!(collect_cycles().unwrap().reclaimed, 1);
        drop(rooted);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn collection_matches_an_independent_reachability_oracle() {
        enable_cycle_collection();
        let mut seed = 0x517c_c1b7_u64;
        for _ in 0..200 {
            let mut next = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                (seed >> 32) as usize
            };
            let cells: Vec<_> = (0..12).map(|_| V::reference(V::Unit)).collect();
            let mut edges = vec![Vec::new(); cells.len()];
            for (i, cell) in cells.iter().enumerate() {
                edges[i] = (0..next() % 5).map(|_| next() % cells.len()).collect();
                cell.write_reference(V::Array(Shared::new(
                    edges[i].iter().map(|i| cells[*i].clone()).collect(),
                )));
            }
            let roots: Vec<_> = (0..next() % 4).map(|_| next() % cells.len()).collect();
            let retained: Vec<_> = roots.iter().map(|i| cells[*i].clone()).collect();
            let mut reachable = [false; 12];
            let mut work = roots;
            while let Some(i) = work.pop() {
                if !std::mem::replace(&mut reachable[i], true) {
                    work.extend(edges[i].iter().copied());
                }
            }
            drop(cells);
            collect_cycles().unwrap();
            assert_eq!(
                LIVE.with(Cell::get),
                reachable.iter().filter(|v| **v).count() * 2
            );
            drop(retained);
            collect_cycles().unwrap();
            assert_eq!(LIVE.with(Cell::get), 0);
        }
    }
}
