//! Where a module's symbols and references are, so that a lookup does not go
//! through all of them. Each lookup keeps the order of the module.
use super::{
    ResolvedModule, ResolvedReference, ResolvedScope, ResolvedSymbol, ScopeId, SymbolId, SymbolKind,
};
use seseragi_syntax::{ByteSpan, SurfaceDecl};
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};

/// Built at the first lookup. The resolver has added every symbol and
/// reference by then, and nothing changes them later.
#[derive(Debug, Default)]
pub struct ResolvedIndex(OnceLock<Positions>);

#[derive(Debug, Default)]
struct Positions {
    ids: HashMap<SymbolId, usize>,
    declarations: HashMap<(usize, usize), Vec<usize>>,
    scopes: HashMap<(usize, usize), Vec<usize>>,
    symbols: HashMap<(usize, usize), Vec<usize>>,
    spellings: HashMap<String, Vec<usize>>,
    canonicals: HashMap<String, Vec<usize>>,
    /// The symbols of type parameters, by scope.
    type_parameters: BTreeMap<ScopeId, Vec<usize>>,
    references: BTreeMap<(usize, usize), Vec<usize>>,
}

/// A copy can be changed before its first lookup.
impl Clone for ResolvedIndex {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for ResolvedIndex {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ResolvedIndex {}

fn key(span: ByteSpan) -> (usize, usize) {
    (span.start, span.end)
}

impl ResolvedModule {
    fn positions(&self) -> &Positions {
        let positions = self.index.0.get_or_init(|| {
            let mut positions = Positions::default();
            for (at, symbol) in self.symbols.iter().enumerate() {
                positions.ids.entry(symbol.id).or_insert(at);
                positions
                    .symbols
                    .entry(key(symbol.origin))
                    .or_default()
                    .push(at);
                positions
                    .spellings
                    .entry(symbol.spelling.clone())
                    .or_default()
                    .push(at);
                if symbol.kind == SymbolKind::TypeParameter {
                    positions
                        .type_parameters
                        .entry(symbol.scope)
                        .or_default()
                        .push(at);
                }
                if let Some(canonical) = &symbol.canonical {
                    positions
                        .canonicals
                        .entry(canonical.clone())
                        .or_default()
                        .push(at);
                }
            }
            for (at, declaration) in self.declarations.iter().enumerate() {
                positions
                    .declarations
                    .entry(key(declaration.span()))
                    .or_default()
                    .push(at);
            }
            for (at, scope) in self.scopes.iter().enumerate() {
                positions
                    .scopes
                    .entry(key(scope.origin))
                    .or_default()
                    .push(at);
            }
            for (at, reference) in self.references.iter().enumerate() {
                positions
                    .references
                    .entry(key(reference.origin))
                    .or_default()
                    .push(at);
            }
            positions
        });
        debug_assert_eq!(positions.ids.len(), self.symbols.len());
        positions
    }

    pub fn symbol(&self, id: SymbolId) -> Option<&ResolvedSymbol> {
        self.positions().ids.get(&id).map(|at| &self.symbols[*at])
    }

    pub fn scope(&self, id: ScopeId) -> Option<&ResolvedScope> {
        // The resolver numbers the scopes in their order.
        self.scopes
            .get(id.0 as usize)
            .filter(|scope| scope.id == id)
    }

    /// The declarations that take up exactly this part of the source.
    pub fn declarations_at(&self, origin: ByteSpan) -> impl Iterator<Item = &SurfaceDecl> {
        self.positions()
            .declarations
            .get(&key(origin))
            .into_iter()
            .flatten()
            .map(|at| &self.declarations[*at])
    }

    /// The scopes of exactly this part of the source.
    pub fn scopes_at(&self, origin: ByteSpan) -> impl Iterator<Item = &ResolvedScope> {
        self.positions()
            .scopes
            .get(&key(origin))
            .into_iter()
            .flatten()
            .map(|at| &self.scopes[*at])
    }

    /// The symbols declared at exactly this place.
    pub fn symbols_at(&self, origin: ByteSpan) -> impl Iterator<Item = &ResolvedSymbol> {
        self.listed(self.positions().symbols.get(&key(origin)))
    }

    pub fn symbols_spelled(&self, spelling: &str) -> impl Iterator<Item = &ResolvedSymbol> {
        self.listed(self.positions().spellings.get(spelling))
    }

    pub fn symbols_named(&self, canonical: &str) -> impl Iterator<Item = &ResolvedSymbol> {
        self.listed(self.positions().canonicals.get(canonical))
    }

    /// The references written at exactly this place.
    pub fn references_at(&self, origin: ByteSpan) -> impl Iterator<Item = &ResolvedReference> {
        self.positions()
            .references
            .get(&key(origin))
            .into_iter()
            .flatten()
            .map(|at| &self.references[*at])
    }

    /// The references inside `span`, in the order of the source.
    pub fn references_within(&self, span: ByteSpan) -> impl Iterator<Item = &ResolvedReference> {
        self.positions()
            .references
            .range((span.start, 0)..=(span.end, usize::MAX))
            .filter(move |((_, end), _)| *end <= span.end)
            .flat_map(|(_, at)| at)
            .map(|at| &self.references[*at])
    }

    /// The scopes that hold type parameters.
    pub fn type_parameter_scopes(&self) -> impl Iterator<Item = &ResolvedScope> {
        self.positions()
            .type_parameters
            .keys()
            .filter_map(|scope| self.scope(*scope))
    }

    pub fn type_parameters_in(&self, scope: ScopeId) -> impl Iterator<Item = &ResolvedSymbol> {
        self.listed(self.positions().type_parameters.get(&scope))
    }

    fn listed<'a>(
        &'a self,
        at: Option<&'a Vec<usize>>,
    ) -> impl Iterator<Item = &'a ResolvedSymbol> {
        at.into_iter().flatten().map(|at| &self.symbols[*at])
    }
}
