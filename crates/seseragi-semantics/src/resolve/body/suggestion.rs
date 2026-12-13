//! Close names for an unresolved reference. A candidate is a name the
//! reference could use where it stands: a binding in an enclosing scope, a
//! Prelude name, or an export of the module a namespace alias names.
use super::Resolver;
use crate::{
    prelude::{
        PROVIDED_CONSTRUCTORS, PURE_FUNCTION_NAMES, STANDALONE_TYPE_NAMES, SUM_TYPES, TRAIT_METHODS,
    },
    ScopeId, SymbolNamespace,
};
use seseragi_project::closest_name;
use std::collections::BTreeSet;

impl Resolver {
    /// The closest name in `namespace` visible from `scope`, if one is close.
    pub(super) fn closest_visible_name(
        &self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        spelling: &str,
    ) -> Option<String> {
        if spelling.contains('.') {
            return None;
        }
        let mut chain = BTreeSet::new();
        let mut current = Some(scope);
        while let Some(scope) = current {
            chain.insert(scope);
            current = self
                .scopes
                .get(scope.0 as usize)
                .and_then(|scope| scope.parent);
        }
        let mut candidates = self
            .names
            .keys()
            .filter(|(scope, candidate_namespace, _)| {
                *candidate_namespace == namespace && chain.contains(scope)
            })
            .map(|(_, _, name)| name.as_str())
            .collect::<BTreeSet<_>>();
        match namespace {
            SymbolNamespace::Value => {
                // Boolean literals are tokens, not bindings, but are written
                // where a value name is.
                candidates.extend(["True", "False"]);
                candidates.extend(PURE_FUNCTION_NAMES.iter().copied());
                candidates.extend(
                    crate::effect_ops::known_effect_operations()
                        .map(|operation| operation.surface_name),
                );
                candidates.extend(
                    SUM_TYPES
                        .iter()
                        .flat_map(|sum_type| sum_type.variants.iter().map(|variant| variant.name)),
                );
                candidates.extend(TRAIT_METHODS.iter().map(|method| method.name));
                candidates.extend(
                    PROVIDED_CONSTRUCTORS
                        .iter()
                        .flat_map(|provided| provided.constructors.iter().copied()),
                );
            }
            SymbolNamespace::Type => {
                candidates.extend(STANDALONE_TYPE_NAMES.iter().copied());
                candidates.extend(SUM_TYPES.iter().map(|sum_type| sum_type.name));
            }
            _ => return None,
        }
        closest_name(spelling, candidates)
    }
}
