use crate::{
    prelude::{
        is_standalone_symbol, provided_constructors_for, sum_type_for_symbol, trait_methods_named,
        PreludeSumType,
    },
    ResolveIssue, ResolvedModule, ResolvedReference, ResolvedScope, ResolvedSymbol, ScopeId,
    ScopeKind, SymbolId, SymbolKind, SymbolNamespace,
};
use seseragi_syntax::{
    parse_module_interface, parse_surface_ast, ByteSpan, ModuleInterface, SurfaceForeignMember,
    SurfaceModule,
};
use std::collections::BTreeMap;

mod declarations;
mod expression;
mod imports;
mod instances;
mod namespace;
mod namespace_deprecations;
mod operator_chains;
mod pattern;
mod scheme_types;
mod suggestion;
#[cfg(test)]
mod tests;

pub fn resolve_module(source_name: impl Into<String>, source: &str) -> ResolvedModule {
    let source_name = source_name.into();
    let interface = parse_module_interface(source_name, source);
    resolve_module_from_interface(interface, source)
}

pub(crate) fn resolve_module_from_interface(
    interface: ModuleInterface,
    source: &str,
) -> ResolvedModule {
    let mut surface =
        expand_impl_operator_instances(parse_surface_ast(interface.source.clone(), source));
    let operator_issues = operator_chains::normalize_operator_chains(&mut surface.declarations, []);
    resolve_surface_module(interface, surface, Vec::new(), operator_issues)
}

pub fn resolve_linked_module(
    linked: seseragi_project::LinkedModule,
    source: &str,
) -> ResolvedModule {
    let mut surface =
        expand_impl_operator_instances(parse_surface_ast(linked.interface.source.clone(), source));
    let imported_fixities = linked.dependencies.iter().flat_map(|dependency| {
        dependency.imports.iter().filter_map(|import| {
            let seseragi_project::LinkedImport::Operator {
                spelling, operator, ..
            } = import
            else {
                return None;
            };
            Some((
                spelling.clone(),
                operator.fixity.clone(),
                operator.precedence,
            ))
        })
    });
    let operator_issues =
        operator_chains::normalize_operator_chains(&mut surface.declarations, imported_fixities);
    let (dependency_instances, dependency_instance_issues) =
        instances::resolve_dependency_instances(&linked.dependencies);
    let mut resolver = Resolver::new(&linked.interface.module, module_origin(&surface));
    resolver.namespace_deprecations =
        namespace_deprecations::linked(&linked.dependencies, &linked.interface);
    resolver.operator_deprecations = linked
        .dependencies
        .iter()
        .flat_map(|dependency| dependency.interface.operator_deprecations.iter().cloned())
        .collect();
    resolver.issues.extend(operator_issues);
    resolver.issues.extend(dependency_instance_issues);
    declarations::register_module_declarations(&mut resolver, &surface.declarations);
    register_foreign_namespaces(&mut resolver, &surface.foreign_modules);
    let mut imports = imports::register_linked_imports(&mut resolver, &linked.dependencies);
    imports.extend(imports::register_namespace_re_exports(
        &mut resolver,
        &linked.dependencies,
        &linked.interface,
    ));
    for import in &mut imports {
        import.reexported_as = linked
            .interface
            .exports
            .iter()
            .find(|export| {
                export.symbol == import.export.symbol
                    && export.namespace == import.export.namespace
                    && export.name == import.local_name
            })
            .map(|export| export.name.clone());
    }
    declarations::resolve_declarations(&mut resolver, &surface.declarations);
    finish_resolved_module(
        linked.interface,
        surface,
        imports,
        dependency_instances,
        resolver,
    )
}

fn expand_impl_operator_instances(mut surface: SurfaceModule) -> SurfaceModule {
    surface.declarations = surface
        .declarations
        .into_iter()
        .flat_map(|declaration| {
            let instances = seseragi_syntax::impl_operator_instances(&declaration);
            std::iter::once(declaration).chain(instances)
        })
        .collect();
    surface
}

fn resolve_surface_module(
    interface: ModuleInterface,
    surface: SurfaceModule,
    imports: Vec<crate::ResolvedImport>,
    operator_issues: Vec<ResolveIssue>,
) -> ResolvedModule {
    let module_origin = module_origin(&surface);
    let mut resolver = Resolver::new(&interface.module, module_origin);
    resolver.issues.extend(operator_issues);
    declarations::register_module_declarations(&mut resolver, &surface.declarations);
    register_foreign_namespaces(&mut resolver, &surface.foreign_modules);
    declarations::register_imports(&mut resolver, &interface, &surface);
    declarations::resolve_declarations(&mut resolver, &surface.declarations);

    finish_resolved_module(interface, surface, imports, Vec::new(), resolver)
}

fn register_foreign_namespaces(
    resolver: &mut Resolver,
    modules: &[seseragi_syntax::SurfaceForeignModule],
) {
    for namespace in modules.iter().flat_map(|module| module.members.iter()) {
        register_foreign_namespace(resolver, namespace);
    }
}

fn register_foreign_namespace(resolver: &mut Resolver, member: &SurfaceForeignMember) {
    let SurfaceForeignMember::Namespace {
        name, name_span, ..
    } = member
    else {
        return;
    };
    resolver.register_module(
        SymbolNamespace::Module,
        SymbolKind::ModuleImport,
        name,
        *name_span,
    );
}

fn finish_resolved_module(
    interface: ModuleInterface,
    surface: SurfaceModule,
    mut imports: Vec<crate::ResolvedImport>,
    dependency_instances: Vec<crate::ResolvedDependencyInstance>,
    mut resolver: Resolver,
) -> ResolvedModule {
    merge_selected_imports(&mut imports, resolver.namespace_imports.take_selected());
    merge_selected_imports(&mut imports, std::mem::take(&mut resolver.prelude_imports));
    let mut namespaces = seseragi_syntax::namespace_deprecations(&interface.module, &surface, true)
        .into_iter()
        .map(|metadata| crate::ResolvedNamespaceDeprecation {
            path: metadata.name.clone(),
            own_declaration: Some(metadata.declaration),
            metadata,
            reexport_origin: None,
        })
        .collect::<Vec<_>>();
    namespaces.append(&mut resolver.namespace_deprecations);
    let scoped_names = resolver.take_scoped_names();
    let namespace_exports = resolver.namespace_imports.exports();
    ResolvedModule {
        schema: 2,
        stage: "resolved-ast".to_owned(),
        source: surface.source,
        module: interface.module,
        dependencies: interface.dependencies,
        imports,
        dependency_instances,
        foreign_modules: surface.foreign_modules,
        declarations: surface.declarations,
        deprecations: surface.deprecations,
        namespace_deprecations: namespaces,
        operator_deprecations: resolver.operator_deprecations,
        scopes: resolver.scopes,
        symbols: resolver.symbols,
        references: resolver.references,
        issues: resolver.issues,
        field_shorthands: resolver.field_shorthands,
        scoped_names,
        namespace_exports,
        index: Default::default(),
    }
}

fn merge_selected_imports(
    imports: &mut Vec<crate::ResolvedImport>,
    selected: Vec<crate::ResolvedImport>,
) {
    for selected in selected {
        let same_binding = |candidate: &crate::ResolvedImport| {
            candidate.specifier == selected.specifier
                && candidate.module == selected.module
                && candidate.export.namespace == selected.export.namespace
                && candidate.export.symbol == selected.export.symbol
        };
        if imports.iter().any(|candidate| {
            candidate.in_scope
                && same_binding(candidate)
                && candidate.local_name == selected.local_name
        }) {
            continue;
        }
        if let Some(hidden) = imports
            .iter_mut()
            .find(|candidate| !candidate.in_scope && same_binding(candidate))
        {
            *hidden = selected;
        } else {
            imports.push(selected);
        }
    }
}

fn module_origin(surface: &SurfaceModule) -> ByteSpan {
    match (surface.declarations.first(), surface.declarations.last()) {
        (Some(first), Some(last)) => ByteSpan {
            start: declaration_span(first).start,
            end: declaration_span(last).end,
        },
        _ => ByteSpan { start: 0, end: 0 },
    }
}

pub(super) struct Resolver {
    module: String,
    scopes: Vec<ResolvedScope>,
    symbols: Vec<ResolvedSymbol>,
    references: Vec<ResolvedReference>,
    issues: Vec<ResolveIssue>,
    names: BTreeMap<(ScopeId, SymbolNamespace, String), SymbolId>,
    trait_methods: BTreeMap<(ScopeId, String), Vec<SymbolId>>,
    trait_methods_by_trait: BTreeMap<(SymbolId, String), SymbolId>,
    nullary_constructors: std::collections::BTreeSet<SymbolId>,
    /// The types that `Name { field: value }` builds.
    structs: std::collections::BTreeSet<SymbolId>,
    dependency_symbols: BTreeMap<(SymbolNamespace, String), SymbolId>,
    prelude_names: BTreeMap<(SymbolNamespace, String), SymbolId>,
    /// Hidden imports behind Prelude constructors that a standard module
    /// exports, such as `StdinUnavailable` from `std/stdin`.
    prelude_imports: Vec<crate::ResolvedImport>,
    namespace_imports: namespace::NamespaceImports,
    /// The local names of imported opaque ADTs and newtypes. When such a
    /// name is not also a visible value, its constructor was not exported:
    /// an opaque type's representation stays in its defining module
    /// (spec 6.4).
    opaque_imports: std::collections::BTreeSet<String>,
    namespace_deprecations: Vec<crate::ResolvedNamespaceDeprecation>,
    operator_deprecations: Vec<seseragi_syntax::InterfaceOperatorDeprecation>,
    field_shorthands: Vec<crate::FieldShorthand>,
    scoped_names: crate::ScopedNames,
}

impl Resolver {
    fn new(module: &str, origin: ByteSpan) -> Self {
        Self {
            module: module.to_owned(),
            scopes: vec![ResolvedScope {
                id: ScopeId(0),
                parent: None,
                kind: ScopeKind::Module,
                origin,
                excluded_origins: Vec::new(),
            }],
            symbols: Vec::new(),
            references: Vec::new(),
            issues: Vec::new(),
            names: BTreeMap::new(),
            trait_methods: BTreeMap::new(),
            trait_methods_by_trait: BTreeMap::new(),
            nullary_constructors: std::collections::BTreeSet::new(),
            structs: std::collections::BTreeSet::new(),
            dependency_symbols: BTreeMap::new(),
            prelude_names: BTreeMap::new(),
            prelude_imports: Vec::new(),
            namespace_imports: namespace::NamespaceImports::default(),
            opaque_imports: std::collections::BTreeSet::new(),
            namespace_deprecations: Vec::new(),
            operator_deprecations: Vec::new(),
            field_shorthands: Vec::new(),
            scoped_names: crate::ScopedNames::default(),
        }
    }

    fn note_binding(&mut self, scope: ScopeId, name: &str, symbol: SymbolId) {
        self.scoped_names.bindings.push(crate::NameBinding {
            scope: Some(scope),
            name: name.to_owned(),
            symbol,
            first_use: self.scoped_names.uses.len(),
        });
    }

    fn note_use(&mut self, scope: ScopeId, name: &str, symbols: Vec<SymbolId>) {
        self.scoped_names.uses.push(crate::NameUse {
            scope,
            name: name.to_owned(),
            symbols,
        });
    }

    /// Adds the names that are bound without a scope of the module: those of the
    /// prelude, and the methods that a trait brings into scope.
    fn take_scoped_names(&mut self) -> crate::ScopedNames {
        let mut scoped_names = std::mem::take(&mut self.scoped_names);
        let prelude = self
            .prelude_names
            .iter()
            .map(|((_, name), symbol)| (None, name, *symbol));
        let symbols = &self.symbols;
        let methods = self.trait_methods.iter().flat_map(|((scope, name), ids)| {
            ids.iter().map(move |id| {
                let provided = symbols[id.0 as usize]
                    .canonical
                    .as_deref()
                    .is_some_and(|canonical| canonical.starts_with("std/prelude::"));
                ((!provided).then_some(*scope), name, *id)
            })
        });
        scoped_names
            .bindings
            .extend(
                prelude
                    .chain(methods)
                    .map(|(scope, name, symbol)| crate::NameBinding {
                        scope,
                        name: name.clone(),
                        symbol,
                        first_use: 0,
                    }),
            );
        scoped_names
    }

    /// Records a field whose value or pattern is its own name.
    fn note_field(&mut self, name: ByteSpan, value: ByteSpan, field: ByteSpan) {
        if name == value {
            self.field_shorthands
                .push(crate::FieldShorthand { name, field });
        }
    }

    pub(super) fn module_scope(&self) -> ScopeId {
        ScopeId(0)
    }

    pub(super) fn is_module_binding(&self, scope: ScopeId, spelling: &str) -> bool {
        self.lookup(scope, SymbolNamespace::Module, spelling)
            .is_some()
    }

    pub(super) fn new_scope(
        &mut self,
        parent: ScopeId,
        kind: ScopeKind,
        origin: ByteSpan,
    ) -> ScopeId {
        let id = ScopeId(self.scopes.len() as u32);
        self.scopes.push(ResolvedScope {
            id,
            parent: Some(parent),
            kind,
            origin,
            excluded_origins: Vec::new(),
        });
        id
    }

    pub(super) fn exclude_from_scope(&mut self, scope: ScopeId, origin: ByteSpan) {
        if let Some(resolved) = self.scopes.get_mut(scope.0 as usize) {
            resolved.excluded_origins.push(origin);
        }
    }

    pub(super) fn register(
        &mut self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        kind: SymbolKind,
        spelling: &str,
        canonical: Option<String>,
        origin: ByteSpan,
    ) -> SymbolId {
        let name = (scope, namespace, spelling.to_owned());
        if let Some(existing) = self.names.get(&name).copied() {
            self.issues.push(ResolveIssue {
                code: "SES-N0002".to_owned(),
                message_key: "name.duplicate-definition".to_owned(),
                primary: origin,
                hint: None,
                suggestion: None,
            });
            return existing;
        }

        let id = self.push_symbol(scope, namespace, kind, spelling, canonical, origin);
        self.names.insert(name, id);
        self.note_binding(scope, spelling, id);
        id
    }

    fn push_symbol(
        &mut self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        kind: SymbolKind,
        spelling: &str,
        canonical: Option<String>,
        origin: ByteSpan,
    ) -> SymbolId {
        let id = SymbolId(self.symbols.len() as u32);
        self.symbols.push(ResolvedSymbol {
            id,
            spelling: spelling.to_owned(),
            canonical,
            namespace,
            kind,
            scope,
            origin,
        });
        id
    }

    pub(super) fn dependency_symbol(
        &mut self,
        namespace: SymbolNamespace,
        kind: SymbolKind,
        spelling: &str,
        canonical: String,
    ) -> SymbolId {
        let key = (namespace, canonical.clone());
        if let Some(symbol) = self.dependency_symbols.get(&key) {
            return *symbol;
        }
        let symbol = self.push_symbol(
            self.module_scope(),
            namespace,
            kind,
            spelling,
            Some(canonical),
            ByteSpan { start: 0, end: 0 },
        );
        self.dependency_symbols.insert(key, symbol);
        symbol
    }

    pub(super) fn bind_alias(
        &mut self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        spelling: &str,
        target: SymbolId,
        origin: ByteSpan,
    ) -> SymbolId {
        let name = (scope, namespace, spelling.to_owned());
        if let Some(existing) = self.names.get(&name).copied() {
            self.issues.push(ResolveIssue {
                code: "SES-N0002".to_owned(),
                message_key: "name.duplicate-definition".to_owned(),
                primary: origin,
                hint: None,
                suggestion: None,
            });
            return existing;
        }
        self.names.insert(name, target);
        self.note_binding(scope, spelling, target);
        target
    }

    pub(super) fn register_module(
        &mut self,
        namespace: SymbolNamespace,
        kind: SymbolKind,
        spelling: &str,
        origin: ByteSpan,
    ) -> SymbolId {
        let canonical = match namespace {
            SymbolNamespace::Trait => format!("{}::trait({spelling})", self.module),
            SymbolNamespace::Operator => format!("{}::operator({spelling})", self.module),
            _ => format!("{}::{spelling}", self.module),
        };
        self.register(
            self.module_scope(),
            namespace,
            kind,
            spelling,
            Some(canonical),
            origin,
        )
    }

    pub(super) fn register_nullary_constructor(&mut self, id: SymbolId) {
        self.nullary_constructors.insert(id);
    }

    pub(super) fn register_struct(&mut self, id: SymbolId) {
        self.structs.insert(id);
    }

    /// The name in front of the braces of `Name { field: value }`. A
    /// constructor there is a name that exists, used in the wrong form.
    pub(super) fn struct_reference(&mut self, scope: ScopeId, spelling: &str, origin: ByteSpan) {
        let before = self.issues.len();
        if self
            .reference(scope, SymbolNamespace::Type, spelling, origin, true)
            .is_some()
            || self.issues.len() == before
        {
            return;
        }
        // An import whose module is not linked yet can be anything.
        let Some(constructor) = self
            .find(scope, SymbolNamespace::Value, spelling, origin)
            .filter(|id| {
                self.symbols
                    .iter()
                    .any(|symbol| symbol.id == *id && symbol.kind == SymbolKind::Constructor)
            })
        else {
            return;
        };
        let hint = if self.nullary_constructors.contains(&constructor) {
            format!("`{spelling}` is a constructor without a value; write `{spelling}` alone")
        } else {
            format!("`{spelling}` is a constructor; write `{spelling} ({{ ... }})`")
        };
        let issue = self.issues.last_mut().expect("an issue was just added");
        issue.code = "SES-N0001".to_owned();
        issue.message_key = "name.constructor-as-struct".to_owned();
        issue.hint = Some(hint);
        issue.suggestion = None;
    }

    /// What a name means in a namespace, without recording a reference.
    fn find(
        &mut self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        spelling: &str,
        origin: ByteSpan,
    ) -> Option<SymbolId> {
        self.lookup(scope, namespace, spelling)
            .or_else(|| {
                self.resolve_namespace_member(scope, namespace, spelling, origin)
                    .ok()
                    .flatten()
            })
            .or_else(|| self.ensure_prelude(namespace, spelling))
    }

    pub(super) fn register_imported_trait_method(
        &mut self,
        trait_id: SymbolId,
        method_name: &str,
        method_id: SymbolId,
    ) {
        self.trait_methods_by_trait
            .entry((trait_id, method_name.to_owned()))
            .or_insert(method_id);
    }

    pub(super) fn register_trait_method(
        &mut self,
        trait_id: SymbolId,
        trait_name: &str,
        spelling: &str,
        origin: ByteSpan,
    ) -> SymbolId {
        let scope = self.module_scope();
        let id = self.push_symbol(
            scope,
            SymbolNamespace::Value,
            SymbolKind::TraitMethod,
            spelling,
            Some(format!("{}::trait({trait_name})::{spelling}", self.module)),
            origin,
        );
        self.trait_methods
            .entry((scope, spelling.to_owned()))
            .or_default()
            .push(id);
        self.trait_methods_by_trait
            .entry((trait_id, spelling.to_owned()))
            .or_insert(id);
        id
    }

    pub(super) fn resolve_qualified_trait_method(
        &mut self,
        trait_id: SymbolId,
        trait_spelling: &str,
        receiver_span: ByteSpan,
        record_receiver_ref: bool,
        field: &str,
        field_span: ByteSpan,
        span: ByteSpan,
    ) {
        if record_receiver_ref {
            // Traits are declared and imported in the module scope only.
            self.note_use(self.module_scope(), trait_spelling, vec![trait_id]);
            self.references.push(ResolvedReference {
                spelling: trait_spelling.to_owned(),
                namespace: SymbolNamespace::Trait,
                target: Some(trait_id),
                candidates: Vec::new(),
                origin: receiver_span,
            });
        }
        let mut method_id = self
            .trait_methods_by_trait
            .get(&(trait_id, field.to_owned()))
            .copied();
        if method_id.is_none()
            && self
                .symbols
                .get(trait_id.0 as usize)
                .and_then(|symbol| symbol.canonical.as_deref())
                .is_some_and(|canonical| canonical.starts_with("std/prelude::"))
        {
            self.materialize_prelude_trait_methods(field);
            method_id = self
                .trait_methods_by_trait
                .get(&(trait_id, field.to_owned()))
                .copied();
        }
        let spelling = format!("{trait_spelling}.{field}");
        self.references.push(ResolvedReference {
            spelling,
            namespace: SymbolNamespace::Value,
            target: method_id,
            candidates: Vec::new(),
            origin: span,
        });
        if method_id.is_none() {
            self.issues.push(ResolveIssue {
                code: "SES-N0001".to_owned(),
                message_key: "name.unresolved".to_owned(),
                primary: field_span,
                hint: Some(format!("trait `{trait_spelling}` has no method `{field}`")),
                suggestion: None,
            });
        }
    }

    fn is_value_receiver(&self, scope: ScopeId, name: &str) -> bool {
        let Some(value_id) = self.lookup(scope, SymbolNamespace::Value, name) else {
            return false;
        };
        self.symbols
            .get(value_id.0 as usize)
            .is_some_and(|symbol| symbol.kind != SymbolKind::Constructor)
            || self.nullary_constructors.contains(&value_id)
    }

    pub(super) fn resolve_direct_trait(&mut self, scope: ScopeId, name: &str) -> Option<SymbolId> {
        if self.is_module_binding(scope, name) || self.is_value_receiver(scope, name) {
            return None;
        }
        if let Some(trait_id) = self.lookup(scope, SymbolNamespace::Trait, name) {
            return Some(trait_id);
        }
        if self.lookup(scope, SymbolNamespace::Type, name).is_some() {
            return None;
        }
        self.ensure_prelude(SymbolNamespace::Trait, name)
    }

    /// Resolves `Js.<name>` to the Prelude function of the TypeScript boundary
    /// types (spec 7.8) when nothing in scope is named `Js`. Returns false
    /// when the receiver is not that unbound `Js`.
    pub(super) fn resolve_js_member(
        &mut self,
        scope: ScopeId,
        receiver: &str,
        field: &str,
        span: ByteSpan,
    ) -> bool {
        if receiver != "Js"
            || self.is_module_binding(scope, receiver)
            || [
                SymbolNamespace::Value,
                SymbolNamespace::Type,
                SymbolNamespace::Trait,
            ]
            .into_iter()
            .any(|namespace| self.lookup(scope, namespace, receiver).is_some())
        {
            return false;
        }
        self.reference(
            scope,
            SymbolNamespace::Value,
            &format!("{receiver}.{field}"),
            span,
            true,
        );
        true
    }

    pub(super) fn resolve_direct_type(
        &mut self,
        scope: ScopeId,
        name: &str,
        receiver_span: ByteSpan,
    ) -> Option<SymbolId> {
        if self.is_module_binding(scope, name) || self.is_value_receiver(scope, name) {
            return None;
        }
        let type_id = self.lookup(scope, SymbolNamespace::Type, name)?;
        self.note_use(scope, name, vec![type_id]);
        self.references.push(ResolvedReference {
            spelling: name.to_owned(),
            namespace: SymbolNamespace::Type,
            target: Some(type_id),
            candidates: Vec::new(),
            origin: receiver_span,
        });
        Some(type_id)
    }

    pub(super) fn reference(
        &mut self,
        scope: ScopeId,
        namespace: SymbolNamespace,
        spelling: &str,
        origin: ByteSpan,
        report_unresolved: bool,
    ) -> Option<SymbolId> {
        let mut target = self.lookup(scope, namespace, spelling);
        let mut candidates = Vec::new();
        let mut namespace_issue = None;
        if target.is_none()
            && matches!(
                namespace,
                SymbolNamespace::Type | SymbolNamespace::Value | SymbolNamespace::Trait
            )
        {
            match self.resolve_namespace_member(scope, namespace, spelling, origin) {
                Ok(resolved) => target = resolved,
                Err(issue) => namespace_issue = Some(issue),
            }
        }
        if target.is_none()
            && namespace == SymbolNamespace::Value
            && is_standalone_symbol(namespace, spelling)
        {
            target = self.ensure_prelude(namespace, spelling);
        }
        if target.is_none() && namespace == SymbolNamespace::Value {
            candidates = self.lookup_trait_methods(scope, spelling);
            if candidates.is_empty() {
                self.materialize_prelude_trait_methods(spelling);
                candidates = self.lookup_trait_methods(scope, spelling);
            }
            if let [candidate] = candidates.as_slice() {
                target = Some(*candidate);
            }
        }
        if target.is_none() {
            target = self.ensure_prelude(namespace, spelling);
        }
        let used = target.into_iter().chain(candidates.iter().copied());
        let used = used.collect::<std::collections::BTreeSet<_>>();
        self.note_use(scope, spelling, used.into_iter().collect());
        self.references.push(ResolvedReference {
            spelling: spelling.to_owned(),
            namespace,
            target,
            candidates,
            origin,
        });
        if let Some(issue) = namespace_issue {
            self.issues.push(issue);
        } else if target.is_none()
            && self
                .references
                .last()
                .is_some_and(|reference| reference.candidates.is_empty())
            && report_unresolved
        {
            let (code, message_key) = if namespace == SymbolNamespace::Operator && spelling == "++"
            {
                ("SES-P0101", "operator.concatenation-unknown")
            } else if namespace == SymbolNamespace::Operator {
                ("SES-P0101", "operator.unknown")
            } else {
                ("SES-N0001", "name.unresolved")
            };
            let hint = (!spelling.contains('.'))
                .then(|| self.namespace_imports.exporters(namespace, spelling))
                .and_then(|exporters| {
                    let (alias, specifier) = exporters.first()?;
                    Some(format!(
                        "write `{alias}.{spelling}`, or add `import {{ {spelling} }} from {specifier:?}`"
                    ))
                })
                .or_else(|| {
                    (namespace == SymbolNamespace::Value && self.opaque_imports.contains(spelling))
                        .then(|| {
                            format!(
                                "`{spelling}` is an imported opaque type; its constructor is private to its defining module"
                            )
                        })
                });
            let type_as_value =
                (hint.is_none() && namespace == SymbolNamespace::Value && code == "SES-N0001")
                    .then(|| self.find(scope, SymbolNamespace::Type, spelling, origin))
                    .flatten();
            let (message_key, hint) = match type_as_value {
                Some(symbol) if self.structs.contains(&symbol) => (
                    "name.struct-as-function",
                    Some(format!(
                        "`{spelling}` is a struct; write `{spelling} {{ ... }}` with its fields"
                    )),
                ),
                Some(_) => (
                    "name.type-as-value",
                    Some(format!("`{spelling}` is a type, not a value")),
                ),
                None => (message_key, hint),
            };
            let suggestion = (hint.is_none() && code == "SES-N0001")
                .then(|| self.closest_visible_name(scope, namespace, spelling))
                .flatten();
            self.issues.push(ResolveIssue {
                code: code.to_owned(),
                message_key: message_key.to_owned(),
                primary: origin,
                hint,
                suggestion,
            });
        }
        target
    }

    fn lookup_trait_methods(&self, mut scope: ScopeId, spelling: &str) -> Vec<SymbolId> {
        loop {
            if let Some(methods) = self.trait_methods.get(&(scope, spelling.to_owned())) {
                return methods.clone();
            }
            let Some(parent) = self
                .scopes
                .get(scope.0 as usize)
                .and_then(|scope| scope.parent)
            else {
                return Vec::new();
            };
            scope = parent;
        }
    }

    fn lookup(
        &self,
        mut scope: ScopeId,
        namespace: SymbolNamespace,
        spelling: &str,
    ) -> Option<SymbolId> {
        loop {
            if let Some(symbol) = self.names.get(&(scope, namespace, spelling.to_owned())) {
                return Some(*symbol);
            }
            let parent = self
                .scopes
                .get(scope.0 as usize)
                .and_then(|scope| scope.parent);
            let parent = parent?;
            scope = parent;
        }
    }

    fn ensure_prelude(&mut self, namespace: SymbolNamespace, spelling: &str) -> Option<SymbolId> {
        let key = (namespace, spelling.to_owned());
        if let Some(symbol) = self.prelude_names.get(&key) {
            return Some(*symbol);
        }
        if let Some(sum_type) = sum_type_for_symbol(namespace, spelling) {
            self.materialize_prelude_sum_type(sum_type);
            return self.prelude_names.get(&key).copied();
        }
        if namespace == SymbolNamespace::Value {
            if let Some(provided) = provided_constructors_for(spelling) {
                let names =
                    imports::register_prelude_constructors(self, provided.owner, provided.module);
                for (name, symbol) in names {
                    self.prelude_names
                        .insert((SymbolNamespace::Value, name), symbol);
                }
                return self.prelude_names.get(&key).copied();
            }
        }
        if !is_standalone_symbol(namespace, spelling) {
            return None;
        }
        let id = self.push_symbol(
            self.module_scope(),
            namespace,
            SymbolKind::Prelude,
            spelling,
            Some(format!("std/prelude::{spelling}")),
            ByteSpan { start: 0, end: 0 },
        );
        self.prelude_names.insert(key, id);
        Some(id)
    }

    fn materialize_prelude_sum_type(&mut self, sum_type: &PreludeSumType) {
        let owner_key = (SymbolNamespace::Type, sum_type.name.to_owned());
        if self.prelude_names.contains_key(&owner_key) {
            return;
        }
        let origin = ByteSpan { start: 0, end: 0 };
        let owner = self.push_symbol(
            self.module_scope(),
            SymbolNamespace::Type,
            SymbolKind::Type,
            sum_type.name,
            Some(sum_type.canonical.to_owned()),
            origin,
        );
        self.prelude_names.insert(owner_key, owner);

        let declaration_scope = self.new_scope(self.module_scope(), ScopeKind::Declaration, origin);
        for parameter in sum_type.type_parameters {
            self.push_symbol(
                declaration_scope,
                SymbolNamespace::Type,
                SymbolKind::TypeParameter,
                parameter,
                Some(format!("{}::{parameter}", sum_type.canonical)),
                origin,
            );
        }
        for variant in sum_type.variants {
            let symbol = self.push_symbol(
                self.module_scope(),
                SymbolNamespace::Value,
                SymbolKind::Constructor,
                variant.name,
                Some(variant.canonical.to_owned()),
                origin,
            );
            self.prelude_names
                .insert((SymbolNamespace::Value, variant.name.to_owned()), symbol);
        }
    }

    fn materialize_prelude_trait_methods(&mut self, spelling: &str) {
        let methods = trait_methods_named(spelling);
        for method in methods {
            if self
                .trait_methods
                .get(&(self.module_scope(), spelling.to_owned()))
                .into_iter()
                .flatten()
                .any(|symbol| {
                    self.symbols
                        .get(symbol.0 as usize)
                        .and_then(|symbol| symbol.canonical.as_deref())
                        == Some(method.canonical)
                })
            {
                continue;
            }
            let trait_id = self.ensure_prelude(SymbolNamespace::Trait, method.trait_name);
            let symbol = self.push_symbol(
                self.module_scope(),
                SymbolNamespace::Value,
                SymbolKind::TraitMethod,
                method.name,
                Some(method.canonical.to_owned()),
                ByteSpan { start: 0, end: 0 },
            );
            self.trait_methods
                .entry((self.module_scope(), method.name.to_owned()))
                .or_default()
                .push(symbol);
            if let Some(trait_id) = trait_id {
                self.trait_methods_by_trait
                    .entry((trait_id, method.name.to_owned()))
                    .or_insert(symbol);
            }
        }
    }
}

pub(super) fn declaration_span(declaration: &seseragi_syntax::SurfaceDecl) -> ByteSpan {
    declaration.span()
}
