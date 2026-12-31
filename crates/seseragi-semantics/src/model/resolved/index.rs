//! Where a module's symbols and references are, so that a lookup does not go
//! through all of them. Each lookup keeps the order of the module.
use super::{
    ResolvedModule, ResolvedReference, ResolvedScope, ResolvedSymbol, ScopeId, SymbolId,
    SymbolKind, SymbolNamespace,
};
use seseragi_syntax::{ByteSpan, SurfaceDecl, TypeRef};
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
    /// The type, newtype, struct and alias declarations, by the place of their
    /// name.
    named: HashMap<(usize, usize), usize>,
    /// The type, newtype and struct declarations, by their name.
    nominal_names: HashMap<String, Vec<usize>>,
    all_instances: Vec<usize>,
    /// The number of type parameters of each declared nominal type, by its name.
    nominals: HashMap<(usize, usize), usize>,
    /// The instances whose first argument is a nominal type of this module.
    instances: HashMap<SymbolId, Vec<usize>>,
    other_instances: Vec<usize>,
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
                if let SurfaceDecl::Alias { name_span, .. } = declaration {
                    positions.named.entry(key(*name_span)).or_insert(at);
                }
                if let SurfaceDecl::Type {
                    name,
                    name_span,
                    type_parameters,
                    ..
                }
                | SurfaceDecl::Newtype {
                    name,
                    name_span,
                    type_parameters,
                    ..
                }
                | SurfaceDecl::Struct {
                    name,
                    name_span,
                    type_parameters,
                    ..
                } = declaration
                {
                    positions.named.entry(key(*name_span)).or_insert(at);
                    positions
                        .nominal_names
                        .entry(name.clone())
                        .or_default()
                        .push(at);
                    positions
                        .nominals
                        .insert(key(*name_span), type_parameters.len());
                }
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
            for (at, declaration) in self.declarations.iter().enumerate() {
                let SurfaceDecl::Instance { arguments, .. } = declaration else {
                    continue;
                };
                positions.all_instances.push(at);
                match arguments
                    .first()
                    .and_then(|first| self.applied_nominal(&positions, first))
                {
                    Some(owner) => positions.instances.entry(owner).or_default().push(at),
                    None => positions.other_instances.push(at),
                }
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

    /// The type, newtype, struct or alias declaration with its name exactly here.
    pub fn type_declaration_named_at(&self, name: ByteSpan) -> Option<&SurfaceDecl> {
        self.positions()
            .named
            .get(&key(name))
            .map(|at| &self.declarations[*at])
    }

    /// The declarations that can give an implementation for the type named
    /// `spelling` or `canonical`: every instance, and the types with that name.
    /// They are in the order of the source.
    pub fn implementations_for(
        &self,
        spelling: Option<&str>,
        canonical: Option<&str>,
    ) -> Vec<&SurfaceDecl> {
        let positions = self.positions();
        let mut found = positions.all_instances.clone();
        found.extend(
            spelling
                .and_then(|name| positions.nominal_names.get(name))
                .into_iter()
                .flatten(),
        );
        found.extend(
            canonical
                .into_iter()
                .flat_map(|canonical| self.symbols_named(canonical))
                .filter(|symbol| symbol.kind == SymbolKind::Type)
                .filter_map(|symbol| positions.named.get(&key(symbol.origin))),
        );
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|at| &self.declarations[at]).collect()
    }

    /// Whether a type, newtype or struct declaration has its name exactly here.
    pub fn declares_nominal(&self, name: ByteSpan) -> bool {
        self.positions().nominals.contains_key(&key(name))
    }

    /// The type of this module that `type_ref` gives all its arguments to.
    /// `None` when it is another type, or when it leaves an argument open.
    fn applied_nominal(&self, positions: &Positions, type_ref: &TypeRef) -> Option<SymbolId> {
        let TypeRef::Named {
            arguments, span, ..
        } = type_ref
        else {
            return None;
        };
        if arguments
            .iter()
            .any(|argument| matches!(argument, TypeRef::Hole { .. }))
        {
            return None;
        }
        let owner = positions
            .references
            .get(&key(*span))?
            .iter()
            .map(|at| &self.references[*at])
            .find(|reference| reference.namespace == SymbolNamespace::Type)?
            .target?;
        let symbol = &self.symbols[*positions.ids.get(&owner)?];
        let parameters = positions.nominals.get(&key(symbol.origin))?;
        (*parameters == arguments.len()).then_some(owner)
    }

    /// The instances for the type `first` of this module, and those whose first
    /// argument is no type of this module, in the order of the source.
    pub fn instances_taking(&self, first: Option<SymbolId>) -> Vec<&SurfaceDecl> {
        let positions = self.positions();
        let mut found = positions.other_instances.clone();
        found.extend(
            first
                .and_then(|first| positions.instances.get(&first))
                .into_iter()
                .flatten(),
        );
        found.sort_unstable();
        found.into_iter().map(|at| &self.declarations[at]).collect()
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
