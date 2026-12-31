//! The local names that an expression sees.
use std::{collections::BTreeMap, rc::Rc};

use super::SemanticValueType;
use crate::{typed::functions::TopLevelPureFunction, SymbolId};

pub(crate) type ScopedCallables = ScopedMap<TopLevelPureFunction>;

/// A map that is cheap to copy, because every statement of a `do` block or a
/// block gets a context of its own. A copy shares the entries, and an addition
/// makes a new layer. A layer joins the one below it when that one is not
/// larger, so there are only a few of them.
#[derive(Debug)]
pub(crate) struct ScopedMap<V>(Vec<Rc<BTreeMap<SymbolId, Rc<V>>>>);

impl<V> Clone for ScopedMap<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<V> Default for ScopedMap<V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<V> ScopedMap<V> {
    pub(crate) fn get(&self, symbol: &SymbolId) -> Option<&V> {
        self.0
            .iter()
            .rev()
            .find_map(|layer| layer.get(symbol))
            .map(Rc::as_ref)
    }

    pub(crate) fn insert(&mut self, symbol: SymbolId, value: V) {
        self.extend([(symbol, value)]);
    }

    /// An added name hides the earlier one of the same symbol.
    pub(crate) fn extend(&mut self, names: impl IntoIterator<Item = (SymbolId, V)>) {
        let mut top = names
            .into_iter()
            .map(|(symbol, value)| (symbol, Rc::new(value)))
            .collect::<BTreeMap<_, _>>();
        if top.is_empty() {
            return;
        }
        while let Some(below) = self.0.pop_if(|below| below.len() <= top.len()) {
            let mut joined = Rc::unwrap_or_clone(below);
            joined.append(&mut top);
            top = joined;
        }
        self.0.push(Rc::new(top));
    }
}

/// The types of the local names, with the names that no context has seen yet.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScopedLocals {
    names: ScopedMap<SemanticValueType>,
    pending: BTreeMap<SymbolId, SemanticValueType>,
}

impl ScopedLocals {
    pub(super) fn new(names: ScopedMap<SemanticValueType>) -> Self {
        Self {
            names,
            pending: BTreeMap::new(),
        }
    }

    pub(crate) fn insert(&mut self, symbol: SymbolId, value: SemanticValueType) {
        self.pending.insert(symbol, value);
    }

    pub(crate) fn extend(&mut self, names: BTreeMap<SymbolId, SemanticValueType>) {
        self.pending.extend(names);
    }

    /// The names added since the last call.
    pub(super) fn take_pending(&mut self) -> BTreeMap<SymbolId, SemanticValueType> {
        std::mem::take(&mut self.pending)
    }

    pub(super) fn add(&mut self, names: BTreeMap<SymbolId, SemanticValueType>) {
        self.names.extend(names);
    }

    pub(super) fn names(&self) -> &ScopedMap<SemanticValueType> {
        &self.names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_added_name_hides_the_earlier_one_only_in_its_own_copy() {
        let mut names = ScopedMap::default();
        names.extend((0..100).map(|at| (SymbolId(at), at)));
        let before = names.clone();
        names.insert(SymbolId(7), 1000);
        assert_eq!(names.get(&SymbolId(7)), Some(&1000));
        assert_eq!(before.get(&SymbolId(7)), Some(&7));
        assert_eq!(names.get(&SymbolId(8)), Some(&8));
        assert_eq!(names.get(&SymbolId(100)), None);
    }

    #[test]
    fn many_single_additions_keep_few_layers() {
        let mut names = ScopedMap::default();
        for at in 0..1000 {
            names.insert(SymbolId(at), at);
        }
        assert!(names.0.len() <= 10, "{}", names.0.len());
        assert!((0..1000).all(|at| names.get(&SymbolId(at)) == Some(&at)));
    }
}
