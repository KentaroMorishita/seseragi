use super::{AnalysisDocument, AnalysisSymbol};
use crate::{FieldShorthand, ScopeId};
use seseragi_syntax::ByteSpan;
use std::collections::BTreeSet;

impl AnalysisDocument {
    /// The symbol that prevents a rename to `new_name`.
    ///
    /// A rename must keep every name bound to the symbol it names now. It fails
    /// when the new name is already taken in the same scope, when a nearer
    /// symbol would capture a renamed use, and when the renamed symbol would
    /// capture a use of an outer symbol.
    pub fn rename_conflict(
        &self,
        identity: &str,
        namespace: &str,
        new_name: &str,
    ) -> Option<&AnalysisSymbol> {
        let targets = self
            .symbols
            .iter()
            .filter(|symbol| symbol.identity == identity && symbol.namespace == namespace)
            .collect::<Vec<_>>();
        self.symbols.iter().find(|other| {
            (other.identity != identity || other.namespace != namespace)
                && other.name == new_name
                && targets
                    .iter()
                    .any(|target| self.renaming_conflicts(target, other))
        })
    }

    /// The record field written as this name alone. Renaming the variable must
    /// spell the field out, because the field keeps its name.
    pub fn field_shorthand(&self, name: ByteSpan) -> Option<FieldShorthand> {
        self.field_shorthands
            .iter()
            .find(|shorthand| shorthand.name == name)
            .copied()
    }

    fn renaming_conflicts(&self, target: &AnalysisSymbol, other: &AnalysisSymbol) -> bool {
        if target.namespace != other.namespace || target.member_owner != other.member_owner {
            return false;
        }
        if target.scope == other.scope {
            return true;
        }
        // Members are selected through their owner, not through scopes.
        if target.member_owner.is_some() {
            return false;
        }
        let (outer, inner) = if self.encloses(target.scope, other.scope) {
            (target, other)
        } else if self.encloses(other.scope, target.scope) {
            (other, target)
        } else {
            return false;
        };
        // A nested type parameter cannot reuse an enclosing one's name.
        (outer.kind == "type-parameter" && inner.kind == "type-parameter")
            || self.is_used_where_visible(outer, inner)
    }

    /// Whether `used` is written by its bare name where `inner` is in scope.
    fn is_used_where_visible(&self, used: &AnalysisSymbol, inner: &AnalysisSymbol) -> bool {
        self.symbol_occurrences
            .iter()
            .filter(|occurrence| occurrence.symbol == used.id)
            .map(|occurrence| occurrence.range)
            .filter(|range| *range != used.definition)
            // `module.name` is not looked up through scopes.
            .filter(|range| range.end - range.start == used.name.len())
            .any(|range| {
                // Members of a `rec` group see each other before their
                // definitions, so a function counts in its whole scope.
                (inner.kind == "function" || inner.definition.start <= range.start)
                    && self.innermost_scope(range.start).is_some_and(|scope| {
                        scope == inner.scope || self.encloses(inner.scope, scope)
                    })
            })
    }

    /// Whether `outer` is a strict ancestor of `inner`.
    fn encloses(&self, outer: ScopeId, inner: ScopeId) -> bool {
        self.ancestors(inner).contains(&outer)
    }

    fn ancestors(&self, scope: ScopeId) -> BTreeSet<ScopeId> {
        let parent = |scope: ScopeId| self.scopes.get(scope.0 as usize)?.parent;
        std::iter::successors(parent(scope), |scope| parent(*scope)).collect()
    }
}
