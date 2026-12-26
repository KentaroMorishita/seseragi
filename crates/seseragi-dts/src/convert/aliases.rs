//! Type aliases whose meaning the converter can write (8.9).
//!
//! `type Url = string` declares no type of its own: a `Url` is a string. Such
//! an alias gets no `opaque type`. Every use of it is converted as if the
//! declaration wrote the aliased type there.
//!
//! The declarations are rewritten before anything is rendered, so a rule that
//! looks at the shape of a type, such as awaiting a Promise, sees the same
//! shape for `type Reply = Promise<string>` as for the Promise itself.

use std::collections::{BTreeMap, BTreeSet};

use seseragi_interop::{PrimitiveDomain, SemanticGraph, SemanticType, SymbolKind, TypeId};

use super::{generated_name_simple, render_type, NameKind, RenderContext};
use crate::config::{EntryConfig, SymbolConfig};
use crate::DiagnosticSeverity;

/// The most nodes that one use of an alias may expand to.
const EXPANSION_LIMIT: usize = 4096;

/// The graph with every such alias written out, and the keys of the aliases.
/// An alias that has settings of its own keeps the type the settings describe.
pub(super) fn write_out(
    graph: &SemanticGraph,
    entry: &EntryConfig,
    file: &str,
) -> (SemanticGraph, BTreeSet<String>) {
    let mut aliases = graph
        .symbols
        .iter()
        .filter(|(key, symbol)| {
            symbol.kind == SymbolKind::Type
                && !entry.symbols.contains_key(*key)
                && may_stand_for(graph, body(graph, symbol.type_ref))
        })
        .map(|(key, _)| key.clone())
        .collect::<BTreeSet<_>>();
    let recursive = aliases
        .iter()
        .filter(|key| reachable(graph, &aliases, key).contains(*key))
        .cloned()
        .collect::<Vec<_>>();
    for key in recursive {
        aliases.remove(&key);
    }
    // An alias that cannot be written stays opaque, and then others may name it.
    loop {
        let rejected = match expand(graph, &aliases) {
            Err(alias) => BTreeSet::from([alias]),
            Ok(expanded) => {
                let rejected = aliases
                    .iter()
                    .filter(|key| !can_be_written(&expanded, entry, file, key))
                    .cloned()
                    .collect::<BTreeSet<_>>();
                if rejected.is_empty() {
                    return (expanded, aliases);
                }
                // One that fails only because it names another one is tried
                // again, with the other as an opaque type.
                rejected
                    .iter()
                    .filter(|key| reachable(graph, &aliases, key).is_disjoint(&rejected))
                    .cloned()
                    .collect()
            }
        };
        aliases.retain(|key| !rejected.contains(key));
    }
}

/// The declared type without the type parameters of the declaration.
fn body(graph: &SemanticGraph, id: TypeId) -> TypeId {
    match graph.types[&id] {
        SemanticType::Generic { body, .. } if !is_generic_function(graph, id) => body,
        _ => id,
    }
}

/// Whether the parameters belong to a function type, as in
/// `type Same = <T>(x: T) => T`, and not to the declaration of a type.
pub(super) fn is_generic_function(graph: &SemanticGraph, id: TypeId) -> bool {
    graph.type_origins.get(&id).is_some_and(|origins| {
        origins
            .iter()
            .any(|origin| origin.rule == "callback-generic-binder")
    })
}

/// Whether the declared type is one that a use can write in place. Objects,
/// classes, enums and unions of literals keep a type of their own.
fn may_stand_for(graph: &SemanticGraph, id: TypeId) -> bool {
    match &graph.types[&id] {
        SemanticType::Primitive { domain } => *domain != PrimitiveDomain::Dynamic,
        SemanticType::Reference { .. }
        | SemanticType::Parameter { .. }
        | SemanticType::Apply { .. }
        | SemanticType::Tuple { .. }
        | SemanticType::Union { .. }
        | SemanticType::Collection { .. }
        | SemanticType::Nullable { .. }
        | SemanticType::Optional { .. }
        | SemanticType::Async { .. }
        | SemanticType::Callable { .. } => true,
        SemanticType::Literal { .. }
        | SemanticType::Generic { .. }
        | SemanticType::Shape { .. }
        | SemanticType::Opaque { .. }
        | SemanticType::Nominal { .. }
        | SemanticType::Intersection { .. }
        | SemanticType::Overload { .. }
        | SemanticType::Namespace { .. }
        | SemanticType::Projection { .. }
        | SemanticType::ShapeTransform { .. }
        | SemanticType::Unresolved { .. } => false,
    }
}

/// The aliases that writing `key` out goes through, with `key` itself when it
/// would never end. A class or an interface on the way ends it, because a use
/// only names them.
fn reachable(graph: &SemanticGraph, aliases: &BTreeSet<String>, key: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut pending = vec![graph.symbols[key].type_ref];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if let SemanticType::Reference { symbol } = &graph.types[&id] {
            if !aliases.contains(symbol) {
                continue;
            }
            found.insert(symbol.clone());
        }
        pending.extend(
            graph
                .related_types(id)
                .into_iter()
                .filter(|id| seen.insert(*id)),
        );
    }
    found
}

/// Whether the converter has a type for the alias once it is written out.
fn can_be_written(graph: &SemanticGraph, entry: &EntryConfig, file: &str, key: &str) -> bool {
    let symbol = &graph.symbols[key];
    let parameters = match &graph.types[&symbol.type_ref] {
        SemanticType::Generic { parameters, .. } => parameters
            .iter()
            .map(|parameter| {
                let name = generated_name_simple(&parameter.name, NameKind::Type);
                (parameter.name.clone(), name)
            })
            .collect(),
        _ => BTreeMap::new(),
    };
    let mut context = RenderContext::new(entry, file, graph);
    let written = render_type(
        body(graph, symbol.type_ref),
        &parameters,
        &SymbolConfig::default(),
        None,
        &mut context,
        key,
    );
    written.is_some()
        && context
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != DiagnosticSeverity::Error)
}

/// Writes out `aliases` everywhere. `Err` names one that grows too large.
fn expand(graph: &SemanticGraph, aliases: &BTreeSet<String>) -> Result<SemanticGraph, String> {
    let mut expansion = Expansion {
        next: graph.types.keys().last().map_or(0, |id| id.0 + 1),
        graph: graph.clone(),
        source: graph,
        aliases,
        budget: 0,
    };
    for id in graph.types.keys() {
        if let Some((key, arguments)) = expansion.alias_use(*id) {
            expansion.budget = EXPANSION_LIMIT;
            let written = expansion
                .write(key, &arguments, &BTreeMap::new())
                .ok_or_else(|| key.to_owned())?;
            let node = expansion.graph.types[&written].clone();
            expansion.graph.types.insert(*id, node);
        }
    }
    let mut graph = expansion.graph;
    for node in graph.types.values_mut() {
        if let SemanticType::Namespace { members } = node {
            members.retain(|_, member| !aliases.contains(member));
        }
    }
    graph.private_symbols.extend(aliases.iter().cloned());
    Ok(graph)
}

/// The types that the parameters of the enclosing aliases stand for.
type Arguments = BTreeMap<(TypeId, u32), TypeId>;

struct Expansion<'a> {
    source: &'a SemanticGraph,
    graph: SemanticGraph,
    aliases: &'a BTreeSet<String>,
    next: u32,
    budget: usize,
}

impl<'a> Expansion<'a> {
    /// The alias that the node names, with the type arguments it writes.
    fn alias_use(&self, id: TypeId) -> Option<(&'a str, Vec<TypeId>)> {
        let (name, arguments) = match &self.source.types[&id] {
            SemanticType::Reference { symbol } => (symbol, Vec::new()),
            SemanticType::Apply {
                constructor,
                arguments,
            } => match &self.source.types[constructor] {
                SemanticType::Reference { symbol } => (symbol, arguments.clone()),
                _ => return None,
            },
            _ => return None,
        };
        let key = self.aliases.get(name)?;
        // The constructor of `List<string>` is a use of `List` without its
        // arguments, which only the whole application can write out.
        let generic = matches!(
            self.source.types[&self.source.symbols[key].type_ref],
            SemanticType::Generic { .. }
        );
        (generic || arguments.is_empty()).then_some((key, arguments))
    }

    /// A copy of what the alias stands for. Copies share no node, because a
    /// rule can treat one use of a type differently from another.
    fn write(&mut self, key: &str, arguments: &[TypeId], outer: &Arguments) -> Option<TypeId> {
        let declared = self.source.symbols[key].type_ref;
        let SemanticType::Generic { parameters, body } = &self.source.types[&declared] else {
            return self.copy(declared, outer);
        };
        let mut inner = Arguments::new();
        for (index, parameter) in parameters.iter().enumerate() {
            let value = match (arguments.get(index), parameter.default) {
                (Some(argument), _) => self.copy(*argument, outer)?,
                (None, Some(default)) => self.copy(default, &inner)?,
                // Not a complete use; the constructor node of an application.
                (None, None) => continue,
            };
            inner.insert((declared, index as u32), value);
        }
        self.copy(*body, &inner)
    }

    fn copy(&mut self, id: TypeId, arguments: &Arguments) -> Option<TypeId> {
        self.budget = self.budget.checked_sub(1)?;
        // An argument is already a copy, and has no alias left in it.
        let Some(mut node) = self.source.types.get(&id).cloned() else {
            return self.duplicate(id);
        };
        if let SemanticType::Parameter { binder, index } = node {
            if let Some(argument) = arguments.get(&(binder, index)) {
                return self.duplicate(*argument);
            }
        }
        if let Some((key, given)) = self.alias_use(id) {
            return self.write(key, &given, arguments);
        }
        let mut complete = true;
        each_child(&mut node, &mut |child| match self.copy(*child, arguments) {
            Some(copy) => *child = copy,
            None => complete = false,
        });
        complete.then(|| self.insert(id, node))
    }

    /// A copy of a type that is already written out.
    fn duplicate(&mut self, id: TypeId) -> Option<TypeId> {
        self.budget = self.budget.checked_sub(1)?;
        let mut node = self.graph.types[&id].clone();
        let mut complete = true;
        each_child(&mut node, &mut |child| match self.duplicate(*child) {
            Some(copy) => *child = copy,
            None => complete = false,
        });
        complete.then(|| self.insert(id, node))
    }

    fn insert(&mut self, original: TypeId, node: SemanticType) -> TypeId {
        let id = TypeId(self.next);
        self.next += 1;
        if let Some(origins) = self.graph.type_origins.get(&original).cloned() {
            self.graph.type_origins.insert(id, origins);
        }
        self.graph.types.insert(id, node);
        id
    }
}

/// Visits the types that `node` is made of. The binder of a parameter is not
/// one of them: it names a declaration.
fn each_child(node: &mut SemanticType, visit: &mut dyn FnMut(&mut TypeId)) {
    match node {
        SemanticType::Primitive { .. }
        | SemanticType::Literal { .. }
        | SemanticType::Reference { .. }
        | SemanticType::Parameter { .. }
        | SemanticType::Namespace { .. }
        | SemanticType::Unresolved { .. }
        // These declare a binder, or a type with an identity of its own.
        | SemanticType::Generic { .. }
        | SemanticType::Nominal { .. }
        | SemanticType::ShapeTransform { .. } => {}
        SemanticType::Apply {
            constructor,
            arguments,
        } => {
            visit(constructor);
            arguments.iter_mut().for_each(visit);
        }
        SemanticType::Shape { fields, .. } => fields
            .values_mut()
            .for_each(|field| visit(&mut field.type_ref)),
        SemanticType::Opaque { arguments, .. } => arguments.iter_mut().for_each(visit),
        SemanticType::Tuple { elements, .. } => elements.iter_mut().for_each(visit),
        SemanticType::Union { members } | SemanticType::Intersection { members } => {
            members.iter_mut().for_each(visit)
        }
        SemanticType::Collection { element, .. } => visit(element),
        SemanticType::Nullable { value }
        | SemanticType::Optional { value }
        | SemanticType::Async { value } => visit(value),
        SemanticType::Callable {
            parameters,
            result,
            receiver,
        } => {
            for parameter in parameters {
                visit(&mut parameter.type_ref);
            }
            visit(result);
            receiver.iter_mut().for_each(visit);
        }
        SemanticType::Overload { signatures } => signatures.iter_mut().for_each(visit),
        SemanticType::Projection { subject, key, .. } => {
            visit(subject);
            key.iter_mut().for_each(visit);
        }
    }
}
