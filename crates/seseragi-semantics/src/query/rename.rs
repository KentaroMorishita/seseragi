use super::{AnalysisDocument, AnalysisSymbol};
use crate::{FieldShorthand, NameBinding, ScopeId};
use seseragi_syntax::ByteSpan;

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
        let is_target =
            |symbol: &AnalysisSymbol| symbol.identity == identity && symbol.namespace == namespace;
        let taken_member = || {
            self.symbols
                .iter()
                .filter(|symbol| is_target(symbol) && symbol.member_owner.is_some())
                .find_map(|target| {
                    self.symbols.iter().find(|other| {
                        !is_target(other)
                            && other.name == new_name
                            && other.namespace == target.namespace
                            && other.member_owner == target.member_owner
                    })
                })
        };
        self.bindings()
            .filter(|(_, target)| is_target(target))
            .find_map(|(target_name, target)| {
                self.bindings()
                    .filter(|(name, other)| {
                        name.name == new_name
                            && other.namespace == target.namespace
                            && !is_target(other)
                    })
                    .find(|(name, other)| {
                        self.bindings_conflict((target_name, target), (name, other))
                    })
                    .map(|(_, other)| other)
            })
            .or_else(taken_member)
    }

    /// The names in scope, without those reached through `module.name`.
    fn bindings(&self) -> impl Iterator<Item = (&NameBinding, &AnalysisSymbol)> {
        self.scoped_names
            .bindings
            .iter()
            .filter_map(|name| Some((name, self.symbols.get(name.symbol.0 as usize)?)))
            .filter(|(name, symbol)| symbol.namespace == "operator" || !name.name.contains('.'))
    }

    /// The record field written as this name alone. Renaming the variable must
    /// spell the field out, because the field keeps its name.
    pub fn field_shorthand(&self, name: ByteSpan) -> Option<FieldShorthand> {
        self.field_shorthands
            .iter()
            .find(|shorthand| shorthand.name == name)
            .copied()
    }

    fn bindings_conflict(
        &self,
        target: (&NameBinding, &AnalysisSymbol),
        other: (&NameBinding, &AnalysisSymbol),
    ) -> bool {
        if target.0.scope == other.0.scope {
            // The methods of two traits can share a name.
            return target.1.member_owner.is_none()
                || other.1.member_owner.is_none()
                || target.1.member_owner == other.1.member_owner;
        }
        let (outer, inner) = if self.encloses(target.0.scope, other.0.scope) {
            (target, other)
        } else if self.encloses(other.0.scope, target.0.scope) {
            (other, target)
        } else {
            return false;
        };
        // A nested type parameter cannot reuse an enclosing one's name.
        (outer.1.kind == "type-parameter" && inner.1.kind == "type-parameter")
            || self.is_used_where_visible(outer.0, inner.0)
    }

    /// Whether `outer` is written by its bare name where `inner` is visible.
    fn is_used_where_visible(&self, outer: &NameBinding, inner: &NameBinding) -> bool {
        self.scoped_names
            .uses
            .iter()
            .skip(inner.first_use)
            .filter(|used| used.name == outer.name && used.symbols.contains(&outer.symbol))
            .any(|used| {
                inner.scope == Some(used.scope) || self.encloses(inner.scope, Some(used.scope))
            })
    }

    /// Whether `outer` is a strict ancestor of `inner`. The prelude, `None`,
    /// encloses the module.
    fn encloses(&self, outer: Option<ScopeId>, inner: Option<ScopeId>) -> bool {
        let Some(inner) = inner else {
            return false;
        };
        let parent = |scope: ScopeId| self.scopes.get(scope.0 as usize)?.parent;
        outer.is_none()
            || std::iter::successors(parent(inner), |scope| parent(*scope))
                .any(|scope| Some(scope) == outer)
    }
}
