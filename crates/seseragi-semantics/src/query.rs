use crate::diagnostics::type_labels::readable_document;
use crate::{
    typed::standard_reference_callables, ResolvedModule, ScopeId, SymbolId, SymbolKind,
    SymbolNamespace, TypeCallableDocument, TypeDocument, TypeParameterDocument, TypeRenderLayout,
    TypeRenderOptions, TypeSchemeDocument, TypedBlockStatement, TypedComprehensionClause,
    TypedConstraint, TypedDecl, TypedDoStatement, TypedEffect, TypedExpr, TypedInstanceMethod,
    TypedModule, TypedMonadDoStatement, TypedParameter, TypedPattern, TypedScheme, TypedType,
};
use serde::Serialize;
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticArtifact, DiagnosticSeverity, InterfaceExport,
    InterfaceType, RelatedDiagnostic,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

mod completion;
mod deprecation;
mod lint;
mod name_ranges;
mod outline;
mod rename;

pub use outline::AnalysisOutlineItem;

use completion::collect_completion_contexts;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisParameter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(skip)]
    pub type_document: TypeDocument,
}

impl AnalysisParameter {
    /// The parameter as a compact signature writes it.
    pub fn label(&self) -> String {
        let type_name = match self.type_document {
            TypeDocument::Function { .. } => format!("({})", self.type_name),
            _ => self.type_name.clone(),
        };
        match &self.name {
            Some(name) => format!("{name}: {type_name}"),
            None => type_name,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisCallable {
    pub identity: String,
    pub name: String,
    pub module: String,
    pub type_parameters: Vec<String>,
    pub parameters: Vec<AnalysisParameter>,
    pub result: String,
    pub constraints: Vec<String>,
    pub signature: String,
    #[serde(skip)]
    pub multiline_signature: String,
    #[serde(skip)]
    pub type_document: TypeSchemeDocument,
    pub remaining_parameters: Vec<AnalysisParameter>,
}

impl AnalysisCallable {
    fn with_remaining(&self, applied: usize) -> Self {
        let mut callable = self.clone();
        callable.remaining_parameters = callable
            .parameters
            .iter()
            .skip(applied.min(callable.parameters.len()))
            .cloned()
            .collect();
        callable
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisSymbol {
    pub id: u32,
    pub identity: String,
    pub name: String,
    pub module: String,
    pub namespace: String,
    pub kind: String,
    pub definition: ByteSpan,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    #[serde(skip)]
    pub multiline_type_name: Option<String>,
    #[serde(skip)]
    pub type_document: Option<TypeDocument>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callable: Option<AnalysisCallable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<seseragi_syntax::Deprecation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_owner: Option<String>,
    #[serde(skip)]
    scope: ScopeId,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisSymbolOccurrence {
    pub range: ByteSpan,
    pub symbol: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisTypeOccurrence {
    pub range: ByteSpan,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(skip)]
    pub multiline_type_name: String,
    #[serde(skip)]
    pub type_document: TypeDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisCallableOccurrence {
    pub range: ByteSpan,
    pub callable: AnalysisCallable,
    /// Where each argument of a call is written, in parameter order. Empty for
    /// a name that is not applied.
    #[serde(skip)]
    pub argument_ranges: Vec<ByteSpan>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisCompletionField {
    pub name: String,
    pub optional: bool,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(skip)]
    pub type_document: TypeDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisCompletionContext {
    pub range: ByteSpan,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(skip)]
    pub type_document: TypeDocument,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_fields: Vec<AnalysisCompletionField>,
    #[serde(skip)]
    pub excluded_ranges: Vec<ByteSpan>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisReferenceItem {
    pub identity: String,
    pub name: String,
    pub module: String,
    pub category: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(skip)]
    pub multiline_signature: Option<String>,
    pub description: String,
    pub type_parameters: Vec<String>,
    pub constraints: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardReferenceSurface {
    pub schema: u32,
    pub kind: &'static str,
    pub language_version: &'static str,
    pub modules: Vec<StandardReferenceModule>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardReferenceModule {
    pub specifier: String,
    pub availability: &'static str,
    pub targets: Vec<String>,
    pub items: Vec<StandardReferenceItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardReferenceItem {
    #[serde(flatten)]
    pub reference: AnalysisReferenceItem,
    pub namespace: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisDocument {
    pub schema: u32,
    pub source: String,
    pub module: String,
    pub diagnostics: DiagnosticArtifact,
    pub symbols: Vec<AnalysisSymbol>,
    pub symbol_occurrences: Vec<AnalysisSymbolOccurrence>,
    pub type_occurrences: Vec<AnalysisTypeOccurrence>,
    pub callable_occurrences: Vec<AnalysisCallableOccurrence>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completion_contexts: Vec<AnalysisCompletionContext>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nominal_bindings: Vec<crate::AnalysisNominalBinding>,
    pub standard_library: &'static [AnalysisReferenceItem],
    #[serde(skip)]
    scopes: Vec<crate::ResolvedScope>,
    #[serde(skip)]
    lint_facts: Vec<Diagnostic>,
    /// Where each import binds a symbol. A symbol that several imports bind
    /// has only one of those places as its `definition`.
    #[serde(skip)]
    import_origins: Vec<(u32, ByteSpan)>,
    #[serde(skip)]
    field_shorthands: Vec<crate::FieldShorthand>,
    #[serde(skip)]
    scoped_names: crate::ScopedNames,
    /// The members of each module alias, by alias.
    #[serde(skip)]
    namespace_members: BTreeMap<String, Vec<AnalysisSymbol>>,
}

impl AnalysisDocument {
    /// Resolve a source value name through its lexical scopes, then consult
    /// the nominal owner proved for that exact binding. This also works when
    /// an unfinished member expression has no valid value-use AST node.
    pub fn members_of_receiver(&self, name: &str, position: usize) -> Vec<&AnalysisSymbol> {
        let mut scope = self.innermost_scope(position);
        let mut selected = None;
        while let Some(id) = scope {
            if let Some(symbol) = self.symbols.iter().find(|symbol| {
                symbol.scope == id
                    && symbol.namespace == "value"
                    && symbol.kind != "inherent-method"
                    && symbol.name == name
                    && (id == ScopeId(0) || symbol.definition.start <= position)
            }) {
                selected = Some(symbol.id);
                break;
            }
            scope = self
                .scopes
                .get(id.0 as usize)
                .and_then(|scope| scope.parent);
        }
        let Some(receiver) = selected.and_then(|binding| {
            self.nominal_bindings
                .iter()
                .find(|fact| fact.binding == binding)
        }) else {
            return Vec::new();
        };
        let mut methods = self
            .symbols
            .iter()
            .filter(|symbol| {
                symbol.kind == "inherent-method"
                    && symbol.member_owner.as_deref() == Some(receiver.owner.as_str())
            })
            .collect::<Vec<_>>();
        methods.sort_by(|left, right| {
            (&left.name, &left.identity).cmp(&(&right.name, &right.identity))
        });
        methods
    }

    pub fn diagnostics(&self) -> &DiagnosticArtifact {
        &self.diagnostics
    }

    /// Combines compiler diagnostics with deterministic authoring guidance for
    /// CLI and editor consumers. Errors suppress speculative lint rules.
    pub fn authoring_diagnostics(&self) -> DiagnosticArtifact {
        let mut artifact = self.diagnostics.clone();
        artifact
            .diagnostics
            .extend(self.lint_diagnostics().diagnostics);
        artifact.diagnostics.sort_by(|left, right| {
            (
                left.primary.start,
                left.primary.end,
                diagnostic_severity_rank(left.severity),
                &left.code,
            )
                .cmp(&(
                    right.primary.start,
                    right.primary.end,
                    diagnostic_severity_rank(right.severity),
                    &right.code,
                ))
        });
        artifact
    }

    /// Runs authoring-only rules over the same resolved symbols used by editor
    /// queries. Compiler diagnostics remain separate and retain their severity.
    pub fn lint_diagnostics(&self) -> DiagnosticArtifact {
        let mut artifact = self.diagnostics.clone();
        artifact.diagnostics.clear();
        if self
            .diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
        {
            return artifact;
        }

        let referenced_symbols = self
            .symbol_occurrences
            .iter()
            .filter_map(|occurrence| {
                let symbol = self.symbols.get(occurrence.symbol as usize)?;
                (occurrence.range != symbol.definition).then_some(occurrence.symbol)
            })
            .collect::<BTreeSet<_>>();

        for symbol in &self.symbols {
            if symbol.kind != "pattern-binding" || symbol.name.starts_with('_') {
                continue;
            }
            let Some(scope) = self.scopes.get(symbol.scope.0 as usize) else {
                continue;
            };
            if !matches!(
                scope.kind,
                crate::ScopeKind::Block | crate::ScopeKind::DoBlock
            ) {
                continue;
            }
            if symbol.definition.start == symbol.definition.end
                || referenced_symbols.contains(&symbol.id)
                || self.lint_facts.iter().any(|fact| {
                    matches!(fact.code.as_str(), "SES-L0304" | "SES-L0305")
                        && fact.related.iter().any(|evidence| {
                            evidence.primary.start == symbol.definition.start
                                && evidence.primary.end == symbol.definition.end
                        })
                })
            {
                continue;
            }
            let primary = ByteRange {
                start: symbol.definition.start,
                end: symbol.definition.end,
            };
            artifact.diagnostics.push(Diagnostic {
                id: String::new(),
                code: "SES-L0301".to_owned(),
                severity: DiagnosticSeverity::Warning,
                message_key: "lint.unused-local-binding".to_owned(),
                primary,
                related: vec![RelatedDiagnostic {
                    source: None,
                    message: format!("`{}` has no resolved references", symbol.name),
                    primary,
                }],
                fixes: Vec::new(),
                type_difference: None,
                inference_conflict: None,
            });
        }
        artifact.diagnostics.extend(self.lint_facts.clone());
        artifact.diagnostics.sort_by(|left, right| {
            (left.primary.start, left.primary.end, &left.code).cmp(&(
                right.primary.start,
                right.primary.end,
                &right.code,
            ))
        });
        for (index, diagnostic) in artifact.diagnostics.iter_mut().enumerate() {
            diagnostic.id = format!("l{}", index + 1);
        }
        artifact
    }

    pub fn symbol_at(&self, position: usize) -> Option<&AnalysisSymbol> {
        let occurrence =
            smallest_containing(&self.symbol_occurrences, position, |item| item.range)?;
        self.symbols.get(occurrence.symbol as usize)
    }

    pub fn type_at(&self, position: usize) -> Option<&AnalysisTypeOccurrence> {
        smallest_containing(&self.type_occurrences, position, |item| item.range)
    }

    pub fn callable_at(&self, position: usize) -> Option<&AnalysisCallable> {
        smallest_containing(&self.callable_occurrences, position, |item| item.range)
            .map(|item| &item.callable)
            .or_else(|| self.symbol_at(position)?.callable.as_ref())
    }

    /// The callable that describes the text at `position`. Unlike
    /// `callable_at`, an argument does not answer with the call around it, and
    /// an applied name answers with the parameters that its call leaves open.
    pub fn callable_named_at(&self, position: usize) -> Option<&AnalysisCallable> {
        let call = smallest_containing(&self.callable_occurrences, position, |item| item.range);
        // Text with a type of its own inside the call is not the callee.
        let enclosing = call
            .filter(|call| {
                self.type_at(position)
                    .is_none_or(|item| span_length(item.range) >= span_length(call.range))
            })
            .map(|call| &call.callable);
        let Some(symbol) = self.symbol_at(position) else {
            return enclosing;
        };
        self.callable_occurrences
            .iter()
            .filter(|item| !item.argument_ranges.is_empty() && contains(item.range, position))
            .min_by_key(|item| span_length(item.range))
            .filter(|item| item.callable.identity == symbol.identity)
            .map(|item| &item.callable)
            .or(symbol.callable.as_ref())
            .or(enclosing.filter(|_| symbol.type_name.is_none()))
    }

    /// The callable whose arguments are being written at `position` of `text`,
    /// and the index of the parameter that the text there belongs to. `None`
    /// once every parameter has its argument.
    pub fn argument_at(&self, text: &str, position: usize) -> Option<(&AnalysisCallable, usize)> {
        let before = text.get(..position)?;
        let written = before.trim_end_matches([' ', '\t']);
        let anchor = written.char_indices().next_back().map(|(index, _)| index);
        let mut enclosing = anchor
            .map(|anchor| self.callables_around(anchor))
            .unwrap_or_default();
        let (anchor, separated) = match anchor {
            Some(anchor) if !enclosing.is_empty() => (anchor, written.len() < position),
            // The cursor is in front of the name of the callable.
            _ => {
                enclosing = self.callables_around(position);
                (position, false)
            }
        };
        // Set once a call around the cursor has all of its arguments.
        let mut complete = false;
        for occurrence in enclosing {
            if occurrence.argument_ranges.is_empty()
                && !text[..occurrence.range.start].trim_end().ends_with('(')
                && self.callable_occurrences.iter().any(|call| {
                    // `f g ` passes `g` to `f`; only `(g ` starts a call of `g`.
                    call.argument_ranges.contains(&occurrence.range)
                        // The call of this name knows its arguments.
                        || !call.argument_ranges.is_empty()
                            && contains(call.range, occurrence.range.start)
                            && call.callable.identity == occurrence.callable.identity
                })
            {
                continue;
            }
            let arguments = occurrence
                .argument_ranges
                .iter()
                .map(|range| parenthesized(text, *range))
                .collect::<Vec<_>>();
            let index = match arguments.iter().position(|range| contains(*range, anchor)) {
                // A blank inside an argument does not end it.
                Some(index) => index + usize::from(separated && arguments[index].end <= position),
                None if complete => continue,
                None => written_before(text, &arguments, anchor),
            };
            if complete && !arguments.iter().any(|range| contains(*range, position)) {
                continue;
            }
            if index < occurrence.callable.parameters.len() {
                return Some((&occurrence.callable, index));
            }
            complete = true;
        }
        None
    }

    /// Smallest first.
    fn callables_around(&self, position: usize) -> Vec<&AnalysisCallableOccurrence> {
        let mut found = self
            .callable_occurrences
            .iter()
            .filter(|item| contains(item.range, position))
            .collect::<Vec<_>>();
        found.sort_by_key(|item| span_length(item.range));
        found
    }

    pub fn completion_at(&self, position: usize) -> Option<&AnalysisCompletionContext> {
        self.completion_contexts
            .iter()
            .filter(|context| contains(context.range, position))
            .filter(|context| {
                !context
                    .excluded_ranges
                    .iter()
                    .any(|range| contains(*range, position))
            })
            .min_by_key(|context| span_length(context.range))
    }

    pub fn definition_of(&self, position: usize) -> Option<ByteSpan> {
        self.symbol_at(position)
            .map(|symbol| symbol.definition)
            .filter(|range| range.end > range.start)
    }

    pub fn visible_symbols(&self, position: usize) -> Vec<&AnalysisSymbol> {
        self.visible_names(position)
            .into_iter()
            .map(|(_, symbol)| symbol)
            .collect()
    }

    /// The names that can be written at `position` without a module alias, with
    /// the symbol each one means. An import with `as` gives its new name.
    pub fn visible_names(&self, position: usize) -> Vec<(&str, &AnalysisSymbol)> {
        let Some(scope) = self.innermost_scope_for_completion(position) else {
            return Vec::new();
        };
        let mut visible_scopes = Vec::new();
        let mut next = Some(scope);
        while let Some(scope_id) = next {
            visible_scopes.push(scope_id);
            next = self
                .scopes
                .get(scope_id.0 as usize)
                .and_then(|scope| scope.parent);
        }
        // Walk from innermost scope outward so an inner binding shadows an
        // outer binding with the same name and namespace, while distinct
        // namespaces (e.g. type vs value) both remain visible.
        let mut seen = BTreeSet::new();
        let mut names = Vec::new();
        for scope_id in visible_scopes {
            let allow_later_binding = self
                .scopes
                .get(scope_id.0 as usize)
                .is_some_and(|scope| scope.kind == crate::ScopeKind::Comprehension);
            let mut scope_names = self
                .scoped_names
                .bindings
                .iter()
                .filter(|binding| {
                    binding
                        .scope
                        .is_none_or(|binding_scope| binding_scope == scope_id)
                        && (binding.scope.is_some() || scope_id == ScopeId(0))
                })
                .filter_map(|binding| {
                    let symbol = self.symbols.get(binding.symbol.0 as usize)?;
                    let qualified = symbol.namespace != "operator" && binding.name.contains('.');
                    (!qualified
                        && symbol.kind != "inherent-method"
                        && symbol.kind != "operator-implementation"
                        && (symbol.scope == ScopeId(0)
                            || allow_later_binding
                            || symbol.definition.start <= position))
                        .then_some((binding.name.as_str(), symbol))
                })
                .collect::<Vec<_>>();
            scope_names.sort_by_key(|(_, symbol)| symbol.id);
            for (name, symbol) in scope_names {
                if seen.insert((name, symbol.namespace.as_str())) {
                    names.push((name, symbol));
                }
            }
        }
        names.sort_by_key(|(_, symbol)| symbol.id);
        names
    }

    /// What can follow `alias.`, or `None` when `alias` is not a module alias.
    pub fn namespace_members(&self, alias: &str) -> Option<&[AnalysisSymbol]> {
        self.namespace_members.get(alias).map(Vec::as_slice)
    }

    /// The symbols that the import item binding its name at `origin` imports.
    /// A type and its constructor can share one item.
    pub fn imported_symbols(&self, origin: ByteSpan) -> impl Iterator<Item = &AnalysisSymbol> {
        self.import_origins
            .iter()
            .filter(move |(_, at)| *at == origin)
            .filter_map(|(symbol, _)| self.symbols.get(*symbol as usize))
    }

    pub fn workspace_symbols(&self) -> Vec<&AnalysisSymbol> {
        let module_prefix = format!("{}::", self.module);
        self.symbols
            .iter()
            .filter(|symbol| {
                symbol.scope == ScopeId(0)
                    && symbol.definition.end > symbol.definition.start
                    && symbol.identity.starts_with(&module_prefix)
                    && !symbol.identity.contains("::local(")
                    && !matches!(
                        symbol.kind.as_str(),
                        "imported"
                            | "module-import"
                            | "parameter"
                            | "pattern-binding"
                            | "prelude"
                            | "type-parameter"
                    )
            })
            .collect()
    }

    pub fn standard_library_catalog(&self) -> &[AnalysisReferenceItem] {
        self.standard_library
    }

    fn innermost_scope_for_completion(&self, position: usize) -> Option<ScopeId> {
        let matches = self
            .scopes
            .iter()
            .filter(|scope| {
                (contains(scope.origin, position)
                    || (scope.origin.start < position && position == scope.origin.end))
                    && !scope
                        .excluded_origins
                        .iter()
                        .any(|span| span.start <= position && position <= span.end)
            })
            .collect::<Vec<_>>();
        // Prefer a child scope ending at `position` (e.g. `fn f x: Int = x‸\n...`)
        // over a strictly enclosing ancestor scope, while letting a sibling scope
        // that starts at `position` beat one ending there.
        matches
            .iter()
            .filter(|candidate| {
                !matches.iter().any(|other| {
                    other.id != candidate.id && self.is_ancestor(candidate.id, other.id)
                })
            })
            .min_by_key(|scope| {
                (
                    position == scope.origin.end,
                    span_length(scope.origin),
                    std::cmp::Reverse(self.scope_depth(scope.id)),
                )
            })
            .map(|scope| scope.id)
            .or(Some(ScopeId(0)))
    }

    fn is_ancestor(&self, ancestor: ScopeId, mut scope: ScopeId) -> bool {
        while let Some(parent) = self
            .scopes
            .get(scope.0 as usize)
            .and_then(|scope| scope.parent)
        {
            if parent == ancestor {
                return true;
            }
            scope = parent;
        }
        false
    }

    fn innermost_scope(&self, position: usize) -> Option<ScopeId> {
        self.scopes
            .iter()
            .filter(|scope| contains(scope.origin, position))
            .min_by_key(|scope| {
                (
                    span_length(scope.origin),
                    std::cmp::Reverse(self.scope_depth(scope.id)),
                )
            })
            .map(|scope| scope.id)
            .or(Some(ScopeId(0)))
    }

    fn scope_depth(&self, mut scope: ScopeId) -> usize {
        let mut depth = 0;
        while let Some(parent) = self
            .scopes
            .get(scope.0 as usize)
            .and_then(|scope| scope.parent)
        {
            depth += 1;
            scope = parent;
        }
        depth
    }
}

fn diagnostic_severity_rank(severity: DiagnosticSeverity) -> u8 {
    match severity {
        DiagnosticSeverity::Error => 0,
        DiagnosticSeverity::Warning => 1,
        DiagnosticSeverity::Information => 2,
        DiagnosticSeverity::Hint => 3,
    }
}

pub fn analysis_document(
    diagnostics: DiagnosticArtifact,
    resolved: ResolvedModule,
    typed: &TypedModule,
) -> AnalysisDocument {
    analysis_document_with_bindings(diagnostics, resolved, typed, Vec::new())
}

pub fn analysis_document_with_bindings(
    diagnostics: DiagnosticArtifact,
    resolved: ResolvedModule,
    typed: &TypedModule,
    nominal_bindings: Vec<crate::AnalysisNominalBinding>,
) -> AnalysisDocument {
    analysis_document_with_source(diagnostics, resolved, typed, nominal_bindings, None)
}

/// Original source is optional for compatibility. Namespace-use positions are
/// only projected when actual lexer tokens prove the owner's source range.
pub fn analysis_document_with_source(
    diagnostics: DiagnosticArtifact,
    resolved: ResolvedModule,
    typed: &TypedModule,
    nominal_bindings: Vec<crate::AnalysisNominalBinding>,
    source: Option<&str>,
) -> AnalysisDocument {
    let deprecations = deprecation::metadata(&resolved);
    let members = deprecation::members::catalog(&resolved, typed);
    let selected_members = deprecation::members::selected_references(&resolved, typed, &members);
    let implementations = deprecation::members::implementations(&resolved, &members);
    let catalog = standard_library_catalog();
    let catalog_callables = &*CATALOG_CALLABLES;
    let (symbol_types, symbol_type_documents, local_callables) =
        collect_symbol_metadata(&resolved, typed);
    let import_callables = imported_callables(&resolved);
    let import_definitions = resolved
        .imports
        .iter()
        .map(|import| (import.symbol, import.origin))
        .collect::<BTreeMap<_, _>>();
    let import_origins = resolved
        .imports
        .iter()
        .map(|import| (import.symbol.0, import.origin))
        .collect();
    let name_ranges = name_ranges::NameRanges::new(&resolved, source);
    let type_parameter_names = name_ranges.type_parameters(&resolved);
    let mut symbols = resolved
        .symbols
        .iter()
        .map(|symbol| {
            let identity = symbol
                .canonical
                .clone()
                .unwrap_or_else(|| format!("{}::local({})", resolved.module, symbol.id.0));
            let callable = local_callables
                .get(&symbol.id)
                .or_else(|| import_callables.get(&symbol.id))
                .or_else(|| catalog_callables.get(&identity))
                .cloned();
            let type_document = symbol_type_documents
                .get(&symbol.id)
                .cloned()
                .or_else(|| symbol_types.get(&symbol.id).map(readable_document))
                .or_else(|| {
                    callable
                        .as_ref()
                        .map(|callable| callable.type_document.type_ref.clone())
                });
            AnalysisSymbol {
                id: symbol.id.0,
                identity: identity.clone(),
                name: symbol.spelling.clone(),
                module: module_from_identity(&identity, &resolved.module),
                namespace: namespace_name(symbol.namespace).to_owned(),
                kind: kind_name(symbol.kind).to_owned(),
                definition: if let Some(name) = type_parameter_names.get(&symbol.id) {
                    *name
                } else if symbol.origin.end > symbol.origin.start {
                    symbol.origin
                } else {
                    import_definitions
                        .get(&symbol.id)
                        .copied()
                        .unwrap_or(symbol.origin)
                },
                type_name: type_document.as_ref().map(render_document_compact),
                multiline_type_name: type_document.as_ref().map(render_document_multiline),
                type_document,
                callable,
                description: standard_description(&identity).map(str::to_owned),
                deprecation: deprecations
                    .get(&symbol.id)
                    .map(|entry| entry.value.clone()),
                member_owner: None,
                scope: symbol.scope,
            }
        })
        .collect::<Vec<_>>();
    for member in &members {
        if let Some(symbol) = member
            .resolved_symbol
            .and_then(|id| symbols.get_mut(id.0 as usize))
        {
            symbol.member_owner = Some(member.owner.clone());
            if member.inherent {
                symbol.kind = "inherent-method".to_owned();
            }
            if member.deprecation.is_some() {
                symbol.deprecation.clone_from(&member.deprecation);
            }
        } else if member.definition.is_some()
            || selected_members
                .iter()
                .chain(&implementations)
                .any(|(selected, _)| selected.identity == member.identity)
        {
            symbols.push(member.analysis_symbol(symbols.len() as u32, &resolved.module));
        }
    }
    let mut symbol_occurrences = resolved
        .symbols
        .iter()
        .filter(|symbol| symbol.origin.end > symbol.origin.start)
        .map(|symbol| AnalysisSymbolOccurrence {
            range: type_parameter_names
                .get(&symbol.id)
                .copied()
                .unwrap_or(symbol.origin),
            symbol: symbol.id.0,
        })
        .filter(|occurrence| occurrence.range.end > occurrence.range.start)
        .collect::<Vec<_>>();
    let namespace_uses = deprecation::namespaces::uses(&resolved, source);
    deprecation::namespaces::project(
        &resolved,
        &namespace_uses,
        &mut symbols,
        &mut symbol_occurrences,
    );
    symbol_occurrences.extend(resolved.references.iter().filter_map(|reference| {
        reference.target.map(|target| AnalysisSymbolOccurrence {
            range: name_ranges.reference(reference.namespace, reference.origin),
            symbol: target.0,
        })
    }));
    let aliases = alias_occurrences(&resolved, &name_ranges, &symbols, &symbol_occurrences);
    symbol_occurrences.extend(aliases);
    let operator_notices = deprecation::operators::catalog(&resolved, typed);
    let operator_uses = deprecation::operators::uses(&resolved, typed, &operator_notices);
    deprecation::operators::project(
        &resolved,
        &operator_notices,
        &operator_uses,
        &mut symbols,
        &mut symbol_occurrences,
    );
    let member_ids = symbols
        .iter()
        .map(|symbol| (symbol.identity.as_str(), symbol.id))
        .collect::<BTreeMap<_, _>>();
    let mut known_occurrences = symbol_occurrences
        .iter()
        .map(|occurrence| {
            (
                occurrence.range.start,
                occurrence.range.end,
                occurrence.symbol,
            )
        })
        .collect::<BTreeSet<_>>();
    for member in members
        .iter()
        .filter(|member| member.resolved_symbol.is_none())
    {
        if let (Some(range), Some(id)) =
            (member.definition, member_ids.get(member.identity.as_str()))
        {
            if known_occurrences.insert((range.start, range.end, *id)) {
                symbol_occurrences.push(AnalysisSymbolOccurrence { range, symbol: *id });
            }
        }
    }
    for (member, range) in selected_members.iter().chain(&implementations) {
        if let Some(id) = member_ids.get(member.identity.as_str()) {
            if known_occurrences.insert((range.start, range.end, *id)) {
                symbol_occurrences.push(AnalysisSymbolOccurrence {
                    range: *range,
                    symbol: *id,
                });
            }
        }
    }

    let mut type_occurrences = Vec::new();
    let mut call_requests = Vec::new();
    collect_typed_occurrences(typed, &mut type_occurrences, &mut call_requests);
    type_occurrences.extend(symbol_occurrences.iter().filter_map(|occurrence| {
        let symbol = symbols.get(occurrence.symbol as usize)?;
        Some(AnalysisTypeOccurrence {
            range: occurrence.range,
            type_name: symbol.type_name.clone()?,
            multiline_type_name: symbol.multiline_type_name.clone()?,
            type_document: symbol.type_document.clone()?,
        })
    }));
    deduplicate_type_occurrences(&mut type_occurrences);

    let callable_by_identity = symbols
        .iter()
        .filter_map(|symbol| Some((symbol.identity.as_str(), symbol.callable.as_ref()?)))
        .chain(
            catalog_callables
                .iter()
                .map(|(identity, callable)| (identity.as_str(), callable)),
        )
        .collect::<BTreeMap<_, _>>();
    let completion_contexts = collect_completion_contexts(typed, &callable_by_identity);
    let mut callable_occurrences = symbol_occurrences
        .iter()
        .filter_map(|occurrence| {
            let callable = symbols
                .get(occurrence.symbol as usize)?
                .callable
                .as_ref()?
                .clone();
            Some(AnalysisCallableOccurrence {
                range: occurrence.range,
                callable,
                argument_ranges: Vec::new(),
            })
        })
        .collect::<Vec<_>>();
    callable_occurrences.extend(call_requests.into_iter().filter_map(
        |(range, identity, argument_ranges)| {
            Some(AnalysisCallableOccurrence {
                range,
                callable: callable_by_identity
                    .get(identity.as_str())?
                    .with_remaining(argument_ranges.len()),
                argument_ranges,
            })
        },
    ));

    let mut deprecated_references = deprecation::references(&resolved, &members, &selected_members);
    deprecated_references.extend(deprecation::namespaces::warnings(&namespace_uses));
    deprecated_references.extend(deprecation::operators::warnings(&operator_uses));
    let lint_facts = lint::collect(&resolved, typed, deprecated_references);
    let namespace_members = resolved
        .namespace_exports
        .iter()
        .map(|namespace| {
            let members = namespace.exports.iter().map(namespace_member).collect();
            (namespace.alias.clone(), members)
        })
        .collect();
    AnalysisDocument {
        schema: 1,
        lint_facts,
        import_origins,
        source: resolved.source.clone(),
        module: resolved.module.clone(),
        diagnostics,
        symbols,
        symbol_occurrences,
        type_occurrences,
        callable_occurrences,
        completion_contexts,
        nominal_bindings,
        standard_library: catalog,
        scopes: resolved.scopes,
        field_shorthands: resolved.field_shorthands,
        scoped_names: resolved.scoped_names,
        namespace_members,
    }
}

/// The uses of the module aliases, such as `arrays` in `arrays.length`. A
/// reference holds only the member. A deprecated module already has its uses in
/// `known`.
fn alias_occurrences(
    resolved: &ResolvedModule,
    name_ranges: &name_ranges::NameRanges,
    symbols: &[AnalysisSymbol],
    known: &[AnalysisSymbolOccurrence],
) -> Vec<AnalysisSymbolOccurrence> {
    let aliases = symbols
        .iter()
        .filter(|symbol| symbol.namespace == "module")
        .map(|symbol| (symbol.name.as_str(), symbol.id))
        .collect::<BTreeMap<_, _>>();
    let mut seen = known
        .iter()
        .filter(|occurrence| {
            symbols
                .get(occurrence.symbol as usize)
                .is_some_and(|symbol| symbol.namespace == "module")
        })
        .map(|occurrence| (occurrence.range.start, occurrence.range.end))
        .collect::<BTreeSet<_>>();
    resolved
        .references
        .iter()
        .filter_map(|reference| {
            let (alias, _) = reference.spelling.split_once('.')?;
            let symbol = *aliases.get(alias)?;
            let range = name_ranges.qualifier(reference)?;
            seen.insert((range.start, range.end))
                .then_some(AnalysisSymbolOccurrence { range, symbol })
        })
        .collect()
}

pub fn diagnostics_only_analysis(
    source: impl Into<String>,
    module: impl Into<String>,
    diagnostics: DiagnosticArtifact,
) -> AnalysisDocument {
    AnalysisDocument {
        schema: 1,
        source: source.into(),
        module: module.into(),
        diagnostics,
        symbols: Vec::new(),
        symbol_occurrences: Vec::new(),
        type_occurrences: Vec::new(),
        callable_occurrences: Vec::new(),
        completion_contexts: Vec::new(),
        nominal_bindings: Vec::new(),
        standard_library: standard_library_catalog(),
        scopes: Vec::new(),
        lint_facts: Vec::new(),
        import_origins: Vec::new(),
        field_shorthands: Vec::new(),
        scoped_names: crate::ScopedNames::default(),
        namespace_members: BTreeMap::new(),
    }
}

fn smallest_containing<T>(
    items: &[T],
    position: usize,
    range: impl Fn(&T) -> ByteSpan,
) -> Option<&T> {
    items
        .iter()
        .filter(|item| contains(range(item), position))
        .min_by_key(|item| span_length(range(item)))
}

fn contains(range: ByteSpan, position: usize) -> bool {
    range.start <= position && position < range.end
}

fn span_length(range: ByteSpan) -> usize {
    range.end.saturating_sub(range.start)
}

fn collect_symbol_metadata(
    resolved: &ResolvedModule,
    typed: &TypedModule,
) -> (
    BTreeMap<SymbolId, TypedType>,
    BTreeMap<SymbolId, TypeDocument>,
    BTreeMap<SymbolId, AnalysisCallable>,
) {
    let mut types = BTreeMap::new();
    let mut type_documents = BTreeMap::new();
    let mut callables = BTreeMap::new();
    for declaration in &typed.declarations {
        match declaration {
            TypedDecl::Alias {
                symbol,
                type_parameters,
                target,
                ..
            } => {
                if let Some(id) = symbol_by_canonical(resolved, symbol) {
                    types.insert(id, target.clone());
                    type_documents.insert(
                        id,
                        TypeDocument::from_typed_type_with_parameters(target, type_parameters),
                    );
                }
            }
            TypedDecl::Adt {
                symbol,
                name,
                type_parameters,
                variants,
                ..
            } => {
                if let Some(id) = symbol_by_canonical(resolved, symbol) {
                    types.insert(
                        id,
                        TypedType::Named {
                            name: name.clone(),
                            arguments: type_parameters
                                .iter()
                                .map(|parameter| named(&parameter.name))
                                .collect(),
                        },
                    );
                }
                for variant in variants {
                    let Some(id) = symbol_by_canonical(resolved, &variant.symbol) else {
                        continue;
                    };
                    types.insert(id, variant.scheme.type_ref.clone());
                    if let Some(callable) = callable_from_scheme(
                        &variant.symbol,
                        &variant.name,
                        &typed.module,
                        &variant.scheme,
                    ) {
                        callables.insert(id, callable);
                    }
                }
            }
            TypedDecl::Struct {
                symbol,
                name,
                type_parameters,
                ..
            } => {
                if let Some(id) = symbol_by_canonical(resolved, symbol) {
                    types.insert(
                        id,
                        TypedType::Named {
                            name: name.clone(),
                            arguments: type_parameters
                                .iter()
                                .map(|parameter| named(&parameter.name))
                                .collect(),
                        },
                    );
                }
            }
            TypedDecl::Let {
                bindings,
                scheme,
                value,
                ..
            } => {
                for binding in bindings {
                    if let Some(id) = symbol_by_canonical(resolved, &binding.symbol) {
                        types.insert(id, binding.type_ref.clone());
                        let binding_scheme = crate::TypedScheme {
                            type_parameters: scheme.type_parameters.clone(),
                            constraints: scheme.constraints.clone(),
                            constraint_identities: scheme.constraint_identities.clone(),
                            type_ref: binding.type_ref.clone(),
                        };
                        if let Some(callable) = callable_from_scheme(
                            &binding.symbol,
                            &binding.name,
                            &typed.module,
                            &binding_scheme,
                        ) {
                            callables.insert(id, callable);
                        }
                    }
                }
                collect_local_symbol_types(resolved, value, &mut types);
            }
            TypedDecl::Fn {
                symbol,
                scheme,
                parameters,
                body,
                ..
            } => {
                if let Some(id) = symbol_by_canonical(resolved, symbol) {
                    let callable = callable_from_parts(
                        symbol,
                        &symbol_name(symbol),
                        &typed.module,
                        &scheme.type_parameters,
                        parameters,
                        &scheme.type_ref,
                        &scheme.constraints,
                    );
                    types.insert(id, callable_typed_type(parameters, &scheme.type_ref));
                    callables.insert(id, callable);
                }
                collect_parameter_types(resolved, parameters, &mut types);
                collect_local_symbol_types(resolved, body, &mut types);
            }
            TypedDecl::EffectFn {
                symbol,
                type_parameters,
                constraints,
                parameters,
                effect,
                body,
                ..
            } => {
                if let Some(id) = symbol_by_canonical(resolved, symbol) {
                    let result = effect_type(effect);
                    let callable = callable_from_parts(
                        symbol,
                        &symbol_name(symbol),
                        &typed.module,
                        type_parameters,
                        parameters,
                        &result,
                        constraints,
                    );
                    types.insert(id, callable_typed_type(parameters, &result));
                    callables.insert(id, callable);
                }
                collect_parameter_types(resolved, parameters, &mut types);
                collect_local_symbol_types(resolved, body, &mut types);
            }
        }
    }
    for instance in &typed.instances {
        let crate::TypedInstanceImplementation::UserDefined { methods } = &instance.implementation
        else {
            continue;
        };
        for method in methods {
            collect_instance_method(resolved, typed, method, &mut types, &mut callables);
        }
    }
    for import in resolved.imports.iter().filter(|import| {
        import.export.namespace == "type"
            && import.export.declaration_kind.as_deref() == Some("alias")
    }) {
        if let Some(representation) = &import.export.representation {
            type_documents.insert(
                import.symbol,
                TypeDocument::from_interface_type_with_parameters(
                    representation,
                    &import.export.scheme.type_parameters,
                ),
            );
        }
    }
    (types, type_documents, callables)
}

fn collect_instance_method(
    resolved: &ResolvedModule,
    typed: &TypedModule,
    method: &TypedInstanceMethod,
    types: &mut BTreeMap<SymbolId, TypedType>,
    callables: &mut BTreeMap<SymbolId, AnalysisCallable>,
) {
    let Some(id) = local_symbol_in_range(
        resolved,
        &method.name,
        method.origin,
        SymbolKind::TraitMethod,
    ) else {
        return;
    };
    let identity = resolved
        .symbols
        .get(id.0 as usize)
        .and_then(|symbol| symbol.canonical.clone())
        .unwrap_or_else(|| format!("{}::local({})", typed.module, id.0));
    let callable = callable_from_parts(
        &identity,
        &method.name,
        &typed.module,
        &method.scheme.type_parameters,
        &method.parameters,
        &method.scheme.type_ref,
        &method.scheme.constraints,
    );
    types.insert(
        id,
        callable_typed_type(&method.parameters, &method.scheme.type_ref),
    );
    callables.insert(id, callable);
    collect_parameter_types(resolved, &method.parameters, types);
    collect_local_symbol_types(resolved, &method.body, types);
}

fn collect_parameter_types(
    resolved: &ResolvedModule,
    parameters: &[TypedParameter],
    types: &mut BTreeMap<SymbolId, TypedType>,
) {
    for parameter in parameters {
        let TypedParameter::Named {
            name,
            type_ref,
            origin,
        } = parameter
        else {
            continue;
        };
        if let Some(id) = local_symbol_at(resolved, name, *origin) {
            types.insert(id, type_ref.clone());
        }
    }
}

fn collect_local_symbol_types(
    resolved: &ResolvedModule,
    expression: &TypedExpr,
    types: &mut BTreeMap<SymbolId, TypedType>,
) {
    walk_expression(expression, &mut |expression| match expression {
        TypedExpr::Lambda { parameter, .. } => {
            collect_parameter_types(resolved, std::slice::from_ref(parameter), types);
        }
        TypedExpr::Block { statements, .. } => {
            for statement in statements {
                if let TypedBlockStatement::Function {
                    name,
                    parameters,
                    body,
                    effect,
                    origin,
                    ..
                } = statement
                {
                    if let Some(id) =
                        local_symbol_in_range(resolved, name, *origin, SymbolKind::Function)
                    {
                        let result = effect
                            .as_ref()
                            .map(crate::typed::effect_value_type)
                            .unwrap_or_else(|| {
                                crate::typed::application_argument_type_from_expr(body)
                            });
                        types.insert(id, callable_typed_type(parameters, &result));
                    }
                    collect_parameter_types(resolved, parameters, types);
                }
            }
        }
        _ => {}
    });
    walk_patterns(expression, &mut |pattern| {
        if let TypedPattern::Binding {
            symbol, type_ref, ..
        } = pattern
        {
            types.insert(*symbol, type_ref.clone());
        }
    });
}

fn imported_callables(resolved: &ResolvedModule) -> BTreeMap<SymbolId, AnalysisCallable> {
    resolved
        .imports
        .iter()
        .filter_map(|import| {
            let callable = callable_from_interface_export(&import.export)?;
            Some((import.symbol, callable))
        })
        .collect()
}

/// A member of a module alias. The source may not use it, so it has no place
/// among the symbols of the document.
fn namespace_member(export: &InterfaceExport) -> AnalysisSymbol {
    let callable = (export.namespace == "value")
        .then(|| callable_from_interface_export(export))
        .flatten();
    let type_document = (export.namespace == "value")
        .then(|| TypeSchemeDocument::from_interface_scheme(&export.scheme).type_ref);
    AnalysisSymbol {
        id: u32::MAX,
        identity: export.symbol.clone(),
        name: export.name.clone(),
        module: module_from_identity(&export.symbol, ""),
        namespace: export.namespace.clone(),
        kind: match (
            export.namespace.as_str(),
            export.declaration_kind.as_deref(),
        ) {
            ("value", Some("constructor")) => "constructor",
            ("value", _) => "imported",
            (namespace, _) => namespace,
        }
        .to_owned(),
        definition: ByteSpan { start: 0, end: 0 },
        type_name: type_document.as_ref().map(render_document_compact),
        multiline_type_name: type_document.as_ref().map(render_document_multiline),
        type_document,
        callable,
        description: standard_description(&export.symbol).map(str::to_owned),
        deprecation: export.deprecation.clone(),
        member_owner: None,
        scope: ScopeId(0),
    }
}

fn callable_from_interface_export(export: &InterfaceExport) -> Option<AnalysisCallable> {
    let (parameters, _) = split_interface_function(&export.scheme.type_ref);
    if parameters.is_empty() {
        return None;
    }
    let module = module_from_identity(&export.symbol, "");
    Some(finish_callable(
        export.symbol.clone(),
        export.name.clone(),
        module,
        parameters
            .into_iter()
            .enumerate()
            .map(|(index, _)| Some(format!("arg{}", index + 1)))
            .collect(),
        TypeSchemeDocument::from_interface_scheme(&export.scheme),
    ))
}

fn callable_from_scheme(
    identity: &str,
    name: &str,
    module: &str,
    scheme: &TypedScheme,
) -> Option<AnalysisCallable> {
    let (parameters, _) = split_function(&scheme.type_ref);
    if parameters.is_empty() {
        return None;
    }
    Some(finish_callable(
        identity.to_owned(),
        name.to_owned(),
        module.to_owned(),
        parameters
            .into_iter()
            .enumerate()
            .map(|(index, _)| Some(format!("arg{}", index + 1)))
            .collect(),
        TypeSchemeDocument::from_typed_scheme(scheme),
    ))
}

fn callable_from_parts(
    identity: &str,
    name: &str,
    module: &str,
    type_parameters: &[seseragi_syntax::TypeParameter],
    parameters: &[TypedParameter],
    result: &TypedType,
    constraints: &[TypedConstraint],
) -> AnalysisCallable {
    let scheme = TypedScheme {
        type_parameters: type_parameters.to_vec(),
        constraints: constraints.to_vec(),
        constraint_identities: Vec::new(),
        type_ref: callable_typed_type(parameters, result),
    };
    finish_callable(
        identity.to_owned(),
        name.to_owned(),
        module.to_owned(),
        parameters
            .iter()
            .map(|parameter| match parameter {
                TypedParameter::ImplicitUnit { .. } => None,
                TypedParameter::Named { name, .. } => Some(name.clone()),
            })
            .collect(),
        TypeSchemeDocument::from_typed_scheme(&scheme),
    )
}

fn finish_callable(
    identity: String,
    name: String,
    module: String,
    parameter_names: Vec<Option<String>>,
    type_document: TypeSchemeDocument,
) -> AnalysisCallable {
    let callable_document =
        TypeCallableDocument::from_scheme(name.clone(), parameter_names, type_document.clone())
            .expect("analysis callable must contain at least one function parameter");
    let parameters = callable_document
        .parameters
        .iter()
        .map(|parameter| AnalysisParameter {
            name: parameter.name.clone(),
            type_name: render_document_compact(&parameter.type_ref),
            type_document: parameter.type_ref.clone(),
        })
        .collect();
    let result = render_document_compact(&callable_document.result);
    let type_parameters = callable_document
        .type_parameters
        .iter()
        .map(|parameter| {
            render_document_compact(&TypeDocument::TypeConstructor {
                name: parameter.name.clone(),
                arity: parameter.arity,
            })
        })
        .collect();
    let constraints = callable_document
        .constraints
        .iter()
        .map(render_constraint_compact)
        .collect();
    let signature = callable_document.render(TypeRenderOptions::default());
    let multiline_signature = callable_document.render(TypeRenderOptions {
        layout: TypeRenderLayout::Multiline,
        ..TypeRenderOptions::default()
    });
    AnalysisCallable {
        identity,
        name,
        module,
        type_parameters,
        parameters,
        result,
        constraints,
        signature,
        multiline_signature,
        type_document,
        remaining_parameters: Vec::new(),
    }
}

fn callable_typed_type(parameters: &[TypedParameter], result: &TypedType) -> TypedType {
    parameters
        .iter()
        .rev()
        .fold(result.clone(), |result, parameter| {
            let parameter = match parameter {
                TypedParameter::ImplicitUnit { type_ref }
                | TypedParameter::Named { type_ref, .. } => type_ref.clone(),
            };
            TypedType::Function {
                parameter: Box::new(parameter),
                result: Box::new(result),
            }
        })
}

fn callable_type_from_types(parameters: &[TypedType], result: &TypedType) -> TypedType {
    parameters
        .iter()
        .rev()
        .fold(result.clone(), |result, parameter| TypedType::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(result),
        })
}

fn standard_callable_type_document(
    type_parameters: &[seseragi_syntax::TypeParameter],
    constraints: &[TypedConstraint],
    parameters: &[TypedType],
    result: &TypedType,
) -> TypeSchemeDocument {
    let scheme = TypedScheme {
        type_parameters: type_parameters.to_vec(),
        constraints: constraints.to_vec(),
        constraint_identities: Vec::new(),
        type_ref: callable_type_from_types(parameters, result),
    };
    let mut document = TypeSchemeDocument::from_typed_scheme(&scheme);
    document.parameters = type_parameters
        .iter()
        .map(|parameter| TypeParameterDocument {
            name: parameter.name.clone(),
            arity: parameter.arity,
        })
        .collect();
    document
}

fn symbol_by_canonical(resolved: &ResolvedModule, canonical: &str) -> Option<SymbolId> {
    resolved
        .symbols
        .iter()
        .find(|symbol| symbol.canonical.as_deref() == Some(canonical))
        .map(|symbol| symbol.id)
}

fn local_symbol_at(resolved: &ResolvedModule, name: &str, origin: ByteSpan) -> Option<SymbolId> {
    resolved
        .symbols
        .iter()
        .find(|symbol| symbol.spelling == name && symbol.origin == origin)
        .map(|symbol| symbol.id)
}

fn local_symbol_in_range(
    resolved: &ResolvedModule,
    name: &str,
    origin: ByteSpan,
    kind: SymbolKind,
) -> Option<SymbolId> {
    resolved
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.spelling == name
                && symbol.kind == kind
                && symbol.origin.start >= origin.start
                && symbol.origin.end <= origin.end
        })
        .min_by_key(|symbol| span_length(symbol.origin))
        .map(|symbol| symbol.id)
}

/// The catalog is the same for every module, and building it takes longer than
/// checking a small one, so it is built once.
static CATALOG: LazyLock<Vec<AnalysisReferenceItem>> =
    LazyLock::new(build_standard_library_catalog);
static CATALOG_CALLABLES: LazyLock<BTreeMap<String, AnalysisCallable>> =
    LazyLock::new(|| catalog_callables(&CATALOG));

pub fn standard_library_catalog() -> &'static [AnalysisReferenceItem] {
    &CATALOG
}

fn build_standard_library_catalog() -> Vec<AnalysisReferenceItem> {
    let mut items = Vec::new();

    items.push(AnalysisReferenceItem {
        name: ":".to_owned(),
        identity: "std/prelude:::".to_owned(),
        module: "std/prelude".to_owned(),
        category: "Operators".to_owned(),
        kind: "operator".to_owned(),
        signature: Some("A : List<A> -> List<A>".to_owned()),
        multiline_signature: Some("A : List<A> -> List<A>".to_owned()),
        description: "Persistent List cons. Precedence 4, right associative; evaluates head then tail once and shares the tail in O(1). The operator section (:) is a curried function.".to_owned(),
        type_parameters: vec!["A".to_owned()],
        constraints: vec![],
    });

    let task_target = TypeDocument::Named {
        name: "Effect".to_owned(),
        canonical: Some("std/effect::Effect".to_owned()),
        arguments: vec![
            TypeDocument::Record {
                closed: true,
                fields: Vec::new(),
            },
            TypeDocument::Named {
                name: "Never".to_owned(),
                canonical: Some("std/prelude::Never".to_owned()),
                arguments: Vec::new(),
            },
            TypeDocument::Variable {
                name: "A".to_owned(),
                arity: 0,
                arguments: Vec::new(),
            },
        ],
    };
    items.push(AnalysisReferenceItem {
        identity: "std/prelude::Task".to_owned(),
        name: "Task".to_owned(),
        module: "std/prelude".to_owned(),
        category: "Effect".to_owned(),
        kind: "alias".to_owned(),
        signature: Some(format!(
            "alias Task<A> = {}",
            render_document_compact(&task_target)
        )),
        multiline_signature: Some(format!(
            "alias Task<A> =\n{}",
            render_document_multiline(&task_target)
        )),
        description: standard_description("std/prelude::Task")
            .expect("Task has standard Reference documentation")
            .to_owned(),
        type_parameters: vec!["A".to_owned()],
        constraints: Vec::new(),
    });

    for (name, callable) in standard_reference_callables() {
        let category = if callable.trait_identity.is_some() {
            "Traits"
        } else {
            standard_category(name, "std/prelude")
        };
        let callable = finish_callable(
            callable.symbol.clone(),
            name.to_owned(),
            module_from_identity(&callable.symbol, "std/prelude"),
            callable
                .parameters
                .iter()
                .enumerate()
                .map(|(index, _)| Some(format!("arg{}", index + 1)))
                .collect(),
            standard_callable_type_document(
                &callable.type_parameters,
                &callable.constraints,
                &callable.parameters,
                &callable.result,
            ),
        );
        items.push(reference_from_callable(callable, category));
    }

    for operation in crate::effect_ops::known_effect_operations() {
        let callable = effect_operation_callable(operation);
        items.push(reference_from_callable(callable, "Effect"));
    }

    for sum_type in crate::prelude::SUM_TYPES {
        let category = if matches!(sum_type.name, "Ordering" | "Sum" | "Product") {
            "Number"
        } else {
            "Maybe / Either"
        };
        let sum_document = TypeDocument::Named {
            name: sum_type.name.to_owned(),
            canonical: Some(sum_type.canonical.to_owned()),
            arguments: sum_type
                .type_parameters
                .iter()
                .map(|name| TypeDocument::Variable {
                    name: (*name).to_owned(),
                    arity: 0,
                    arguments: Vec::new(),
                })
                .collect(),
        };
        items.push(AnalysisReferenceItem {
            identity: sum_type.canonical.to_owned(),
            name: sum_type.name.to_owned(),
            module: "std/prelude".to_owned(),
            category: category.to_owned(),
            kind: "type".to_owned(),
            signature: Some(render_document_compact(&sum_document)),
            multiline_signature: Some(render_document_multiline(&sum_document)),
            description: standard_description(sum_type.canonical)
                .unwrap_or("Standard algebraic data type.")
                .to_owned(),
            type_parameters: sum_type
                .type_parameters
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            constraints: Vec::new(),
        });
        for variant in sum_type.variants {
            let variant_document = match variant.payload_parameter {
                Some(index) => TypeDocument::Function {
                    parameters: vec![TypeDocument::Variable {
                        name: sum_type.type_parameters[index].to_owned(),
                        arity: 0,
                        arguments: Vec::new(),
                    }],
                    result: Box::new(sum_document.clone()),
                },
                None => sum_document.clone(),
            };
            items.push(AnalysisReferenceItem {
                identity: variant.canonical.to_owned(),
                name: variant.name.to_owned(),
                module: "std/prelude".to_owned(),
                category: category.to_owned(),
                kind: "constructor".to_owned(),
                signature: Some(render_document_compact(&variant_document)),
                multiline_signature: Some(render_document_multiline(&variant_document)),
                description: standard_description(variant.canonical)
                    .unwrap_or("Standard data constructor.")
                    .to_owned(),
                type_parameters: sum_type
                    .type_parameters
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                constraints: Vec::new(),
            });
        }
    }

    for interface in seseragi_project::standard_module_interfaces() {
        for export in &interface.exports {
            let callable = callable_from_interface_export(export);
            let type_document = TypeSchemeDocument::from_interface_scheme(&export.scheme);
            let mut display_type_document = type_document.clone();
            display_type_document.parameters.clear();
            let signature = callable
                .as_ref()
                .map(|callable| callable.signature.clone())
                .or_else(|| Some(render_scheme_compact(&display_type_document)));
            let multiline_signature = callable
                .as_ref()
                .map(|callable| callable.multiline_signature.clone())
                .or_else(|| Some(render_scheme_multiline(&display_type_document)));
            items.push(AnalysisReferenceItem {
                identity: export.symbol.clone(),
                name: export.name.clone(),
                module: interface.module.clone(),
                category: standard_category(&export.name, &interface.module).to_owned(),
                kind: export
                    .declaration_kind
                    .clone()
                    .unwrap_or_else(|| export.namespace.clone()),
                signature,
                multiline_signature,
                description: standard_description(&export.symbol)
                    .unwrap_or_else(|| module_description(&interface.module, export))
                    .to_owned(),
                type_parameters: export
                    .scheme
                    .type_parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
                constraints: type_document
                    .constraints
                    .iter()
                    .map(render_constraint_compact)
                    .collect(),
            });
        }
    }

    for operator in seseragi_syntax::standard_operators() {
        items.push(AnalysisReferenceItem {
            identity: format!("std/prelude::{}", operator.spelling),
            name: operator.spelling.to_owned(),
            module: "std/prelude".to_owned(),
            category: "Operators".to_owned(),
            kind: "operator".to_owned(),
            signature: Some(format!(
                "{} via {}.{}",
                operator.spelling, operator.trait_name, operator.method_name
            )),
            multiline_signature: Some(format!(
                "{} via {}.{}",
                operator.spelling, operator.trait_name, operator.method_name
            )),
            description:
                "Dispatches through the standard trait instance selected by the operand types."
                    .to_owned(),
            type_parameters: Vec::new(),
            constraints: vec![operator.trait_name.to_owned()],
        });
    }
    for operator in seseragi_syntax::standard_trait_operators() {
        items.push(AnalysisReferenceItem {
            identity: format!("std/prelude::{}", operator.spelling),
            name: operator.spelling.to_owned(),
            module: "std/prelude".to_owned(),
            category: "Operators".to_owned(),
            kind: "operator".to_owned(),
            signature: Some(format!(
                "{} via {}.{}",
                operator.spelling, operator.trait_name, operator.method_name
            )),
            multiline_signature: Some(format!(
                "{} via {}.{}",
                operator.spelling, operator.trait_name, operator.method_name
            )),
            description: "Operator spelling for a standard trait method.".to_owned(),
            type_parameters: Vec::new(),
            constraints: vec![operator.trait_name.to_owned()],
        });
    }

    items.push(AnalysisReferenceItem {
        identity: "std/prelude::??".to_owned(),
        name: "??".to_owned(), module: "std/prelude".to_owned(),
        category: "Operators".to_owned(), kind: "operator".to_owned(),
        signature: Some("Maybe<A> ?? A -> A".to_owned()),
        multiline_signature: Some("Maybe<A> ?? A -> A".to_owned()),
        description: "Maybe fallback. Precedence 0, right-associative. Evaluates the left once; evaluates the fallback only for Nothing. Syntax only: no operator section or overload.".to_owned(),
        type_parameters: vec!["A".to_owned()],
        constraints: vec![],
    });

    let trait_items = items
        .iter()
        .filter(|item| item.category == "Traits")
        .flat_map(|item| item.constraints.iter())
        .filter_map(|constraint| constraint.split('<').next())
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>();
    let mut traits = trait_items
        .into_iter()
        .map(|name| AnalysisReferenceItem {
            identity: format!("std/prelude::{name}"),
            name: name.to_owned(),
            module: "std/prelude".to_owned(),
            category: "Traits".to_owned(),
            kind: "trait".to_owned(),
            signature: Some(format!("trait {name}")),
            multiline_signature: Some(format!("trait {name}")),
            description: "Standard type class used for generic dispatch.".to_owned(),
            type_parameters: Vec::new(),
            constraints: Vec::new(),
        })
        .collect::<Vec<_>>();
    items.append(&mut traits);

    items.sort_by(|left, right| {
        left.category
            .cmp(&right.category)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.identity.cmp(&right.identity))
            .then_with(|| left.kind.cmp(&right.kind))
    });
    items.dedup_by(|left, right| left.identity == right.identity && left.kind == right.kind);
    items
}

/// Projects the compiler-owned module interfaces into the human-facing
/// Reference catalog. Registry exports remain the coverage authority; display
/// metadata is joined only by exact canonical identity and declaration kind.
pub fn standard_reference_surface() -> Result<StandardReferenceSurface, String> {
    let mut by_module = BTreeMap::<String, Vec<AnalysisReferenceItem>>::new();
    let mut identities = BTreeSet::new();
    for item in standard_library_catalog() {
        if !identities.insert((
            item.module.clone(),
            item.identity.clone(),
            item.kind.clone(),
        )) {
            return Err(format!(
                "duplicate standard Reference identity/kind: {} ({}) in {}",
                item.identity, item.kind, item.module
            ));
        }
        by_module
            .entry(item.module.clone())
            .or_default()
            .push(item.clone());
    }

    let prelude = by_module
        .remove("std/prelude")
        .ok_or_else(|| "standard Reference is missing std/prelude".to_owned())?
        .into_iter()
        .map(|reference| {
            let namespace = match reference.kind.as_str() {
                "alias" | "type" => "type",
                "trait" => "trait",
                "operator" => "operator",
                "constructor" | "function" => "value",
                kind => return Err(format!("unknown prelude Reference kind: {kind}")),
            };
            Ok(StandardReferenceItem {
                reference,
                namespace: namespace.to_owned(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut modules = vec![StandardReferenceModule {
        specifier: "std/prelude".to_owned(),
        availability: "implicit",
        targets: vec!["process".to_owned(), "browser".to_owned()],
        items: prelude,
    }];

    for module in seseragi_project::standard_module_registry_surface().modules {
        let Some(interface) = module.public_interface else {
            continue;
        };
        let catalog_items = by_module.remove(module.specifier).ok_or_else(|| {
            format!(
                "standard Reference is missing available module {}",
                module.specifier
            )
        })?;
        let expected = interface
            .exports
            .iter()
            .map(|export| {
                (
                    export.symbol.as_str(),
                    export
                        .declaration_kind
                        .as_deref()
                        .unwrap_or(export.namespace.as_str()),
                )
            })
            .collect::<BTreeSet<_>>();
        let namespaces = interface
            .exports
            .iter()
            .map(|export| {
                (
                    (
                        export.symbol.as_str(),
                        export
                            .declaration_kind
                            .as_deref()
                            .unwrap_or(export.namespace.as_str()),
                    ),
                    export.namespace.as_str(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        // Analysis can retain an alternate callable presentation for the same
        // canonical symbol. The registry declaration kind selects the one public
        // Reference entry; an unrelated catalog identity remains an error.
        let items = catalog_items
            .iter()
            .filter(|item| expected.contains(&(item.identity.as_str(), item.kind.as_str())))
            .map(|reference| StandardReferenceItem {
                namespace: namespaces[&(reference.identity.as_str(), reference.kind.as_str())]
                    .to_owned(),
                reference: reference.clone(),
            })
            .collect::<Vec<_>>();
        let actual = items
            .iter()
            .map(|item| {
                (
                    item.reference.identity.as_str(),
                    item.reference.kind.as_str(),
                )
            })
            .collect::<BTreeSet<_>>();
        let unexpected = catalog_items
            .iter()
            .filter(|item| {
                !expected
                    .iter()
                    .any(|(identity, _)| *identity == item.identity.as_str())
            })
            .map(|item| format!("{} ({})", item.identity, item.kind))
            .collect::<Vec<_>>();
        if expected != actual || !unexpected.is_empty() {
            let render = |values: Vec<&(&str, &str)>| {
                values
                    .into_iter()
                    .map(|(identity, kind)| format!("{identity} ({kind})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let missing = render(expected.difference(&actual).collect::<Vec<_>>());
            return Err(format!(
                "standard Reference identity mismatch for {}: missing [{}], extra [{}]",
                module.specifier,
                missing,
                unexpected.join(", ")
            ));
        }
        modules.push(StandardReferenceModule {
            specifier: module.specifier.to_owned(),
            availability: "available",
            targets: module
                .targets
                .iter()
                .map(|target| (*target).to_owned())
                .collect(),
            items,
        });
    }
    if !by_module.is_empty() {
        return Err(format!(
            "standard Reference contains unregistered modules: {}",
            by_module.keys().cloned().collect::<Vec<_>>().join(", ")
        ));
    }

    Ok(StandardReferenceSurface {
        schema: 1,
        kind: "standard-reference",
        language_version: seseragi_project::IMPLEMENTED_LANGUAGE_VERSION,
        modules,
    })
}

fn reference_from_callable(callable: AnalysisCallable, category: &str) -> AnalysisReferenceItem {
    AnalysisReferenceItem {
        identity: callable.identity.clone(),
        name: callable.name.clone(),
        module: callable.module.clone(),
        category: category.to_owned(),
        kind: "function".to_owned(),
        signature: Some(callable.signature.clone()),
        multiline_signature: Some(callable.multiline_signature.clone()),
        description: standard_description(&callable.identity)
            .unwrap_or("Standard function provided by the compiler-owned library surface.")
            .to_owned(),
        type_parameters: callable.type_parameters.clone(),
        constraints: callable.constraints.clone(),
    }
}

fn catalog_callables(catalog: &[AnalysisReferenceItem]) -> BTreeMap<String, AnalysisCallable> {
    let mut callables = standard_reference_callables()
        .into_iter()
        .map(|(name, callable)| {
            let metadata = finish_callable(
                callable.symbol.clone(),
                name.to_owned(),
                module_from_identity(&callable.symbol, "std/prelude"),
                callable
                    .parameters
                    .iter()
                    .enumerate()
                    .map(|(index, _)| Some(format!("arg{}", index + 1)))
                    .collect(),
                standard_callable_type_document(
                    &callable.type_parameters,
                    &callable.constraints,
                    &callable.parameters,
                    &callable.result,
                ),
            );
            (metadata.identity.clone(), metadata)
        })
        .collect::<BTreeMap<_, _>>();
    for operation in crate::effect_ops::known_effect_operations() {
        let callable = effect_operation_callable(operation);
        callables.insert(callable.identity.clone(), callable);
    }
    for interface in seseragi_project::standard_module_interfaces() {
        for export in &interface.exports {
            if let Some(callable) = callable_from_interface_export(export) {
                callables.insert(callable.identity.clone(), callable);
            }
        }
    }
    debug_assert!(catalog.iter().all(|item| item.module.starts_with("std/")));
    callables
}

fn effect_operation_callable(operation: crate::KnownEffectOperation) -> AnalysisCallable {
    let effect = |environment: Vec<(&str, TypedType)>, failure: TypedType, success: TypedType| {
        TypedType::Named {
            name: "Effect".to_owned(),
            arguments: vec![
                TypedType::Record {
                    closed: true,
                    fields: environment
                        .into_iter()
                        .map(|(name, type_ref)| crate::TypedRecordField {
                            name: name.to_owned(),
                            optional: false,
                            type_ref,
                        })
                        .collect(),
                },
                failure,
                success,
            ],
        }
    };
    let (type_parameters, parameters, result) = match operation.surface_name {
        "readLine" => (
            Vec::new(),
            vec![("unit", named("Unit"))],
            effect(
                vec![("stdin", named("Stdin"))],
                named("StdinError"),
                TypedType::Named {
                    name: "Maybe".to_owned(),
                    arguments: vec![named("String")],
                },
            ),
        ),
        "print" | "println" => (
            Vec::new(),
            vec![("text", named("String"))],
            effect(
                vec![("console", named("Console"))],
                named("ConsoleError"),
                named("Unit"),
            ),
        ),
        "printValue" => (
            vec!["A".to_owned()],
            vec![("value", named("A"))],
            effect(
                vec![("console", named("Console"))],
                named("ConsoleError"),
                named("Unit"),
            ),
        ),
        "succeed" => (
            vec!["A".to_owned()],
            vec![("value", named("A"))],
            effect(Vec::new(), named("Never"), named("A")),
        ),
        "fail" => (
            vec!["E".to_owned()],
            vec![("error", named("E"))],
            effect(Vec::new(), named("E"), named("Never")),
        ),
        "mapError" => (
            vec![
                "R".to_owned(),
                "E".to_owned(),
                "F".to_owned(),
                "A".to_owned(),
            ],
            vec![
                (
                    "mapFailure",
                    TypedType::Function {
                        parameter: Box::new(named("E")),
                        result: Box::new(named("F")),
                    },
                ),
                (
                    "effect",
                    TypedType::Named {
                        name: "Effect".to_owned(),
                        arguments: vec![named("R"), named("E"), named("A")],
                    },
                ),
            ],
            TypedType::Named {
                name: "Effect".to_owned(),
                arguments: vec![named("R"), named("F"), named("A")],
            },
        ),
        "fromEither" => (
            vec!["E".to_owned(), "A".to_owned()],
            vec![(
                "value",
                TypedType::Named {
                    name: "Either".to_owned(),
                    arguments: vec![named("E"), named("A")],
                },
            )],
            effect(Vec::new(), named("E"), named("A")),
        ),
        _ => (
            Vec::new(),
            vec![("unit", named("Unit"))],
            effect(Vec::new(), named("Never"), named("Unit")),
        ),
    };
    let constraints = if operation.surface_name == "printValue" {
        vec![TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![named("A")],
        }]
    } else {
        Vec::new()
    };
    let parameter_types = parameters
        .iter()
        .map(|(_, type_ref)| type_ref.clone())
        .collect::<Vec<_>>();
    let scheme = TypedScheme {
        type_parameters: type_parameters
            .into_iter()
            .map(seseragi_syntax::TypeParameter::value)
            .collect(),
        constraints,
        constraint_identities: Vec::new(),
        type_ref: callable_type_from_types(&parameter_types, &result),
    };
    finish_callable(
        operation.semantic_name.to_owned(),
        operation.surface_name.to_owned(),
        if operation.semantic_name.starts_with("std/effect") {
            "std/effect".to_owned()
        } else {
            "std/prelude".to_owned()
        },
        parameters
            .into_iter()
            .map(|(name, _)| Some(name.to_owned()))
            .collect(),
        TypeSchemeDocument::from_typed_scheme(&scheme),
    )
}

fn standard_category(name: &str, module: &str) -> &'static str {
    match module {
        "std/number" | "std/int" | "std/big-int" | "std/decimal" | "std/float" | "std/math" => {
            "Number"
        }
        "std/array" | "std/list" | "std/collection" => "Collection",
        "std/maybe" => "Maybe",
        "std/either" => "Either",
        "std/validation" => "Validation",
        "std/regex" => "Regex",
        "std/bytes" | "std/bytes/base64" | "std/bytes/hex" => "Bytes",
        "std/json" => "JSON",
        "std/text" => "Text",
        "std/signal" => "Signal",
        "std/web/html" => "HTML",
        "std/web/svg" => "SVG",
        "std/web/dom" => "DOM",
        "std/effect" => "Effect",
        "std/prelude"
            if matches!(
                name,
                "map"
                    | "pure"
                    | "apply"
                    | "flatMap"
                    | "append"
                    | "empty"
                    | "encodeJson"
                    | "decodeJson"
            ) =>
        {
            "Traits"
        }
        "std/prelude"
            if matches!(
                name,
                "reduce"
                    | "join"
                    | "sum"
                    | "product"
                    | "combine"
                    | "any"
                    | "all"
                    | "forEach"
                    | "unfold"
                    | "next"
            ) =>
        {
            "Collection"
        }
        _ => "Prelude",
    }
}

fn standard_description(identity: &str) -> Option<&'static str> {
    Some(match identity {
        "std/decimal::Decimal" => "Opaque finite arbitrary-precision decimal value.",
        "std/decimal::DecimalContext" => {
            "Explicit positive precision and rounding policy for decimal operations."
        }
        "std/decimal::DecimalParseError" => {
            "Describes invalid decimal text at a UTF-8 byte offset."
        }
        "std/decimal::InvalidDecimal" => {
            "Reports the first byte where decimal parsing becomes invalid."
        }
        "std/decimal::DecimalContextError" => {
            "Describes an invalid explicit decimal arithmetic context."
        }
        "std/decimal::NonPositiveDecimalPrecision" => {
            "Reports a decimal precision that is zero or negative."
        }
        "std/decimal::DecimalArithmeticError" => {
            "Describes a checked decimal division failure."
        }
        "std/decimal::DecimalDivisionByZero" => "Reports a zero Decimal divisor.",
        "std/decimal::NonTerminatingDecimal" => {
            "Reports an exact quotient with a non-terminating decimal expansion."
        }
        "std/decimal::DecimalConversionError" => {
            "Describes a failed explicit Int or Float conversion."
        }
        "std/decimal::DecimalNotIntegral" => {
            "Reports a Decimal with a nonzero fractional part."
        }
        "std/decimal::DecimalOutsideIntRange" => {
            "Reports an integral Decimal outside the safe Int range."
        }
        "std/decimal::DecimalOutsideFloatRange" => {
            "Reports a Decimal outside the finite binary64 range."
        }
        "std/decimal::FloatNotFinite" => {
            "Reports NaN or infinity at the explicit Float conversion boundary."
        }
        "std/decimal::parse" => "Parses exact Decimal text without binary floating point.",
        "std/decimal::fromInt" => "Converts Int to Decimal exactly.",
        "std/decimal::toIntExact" => {
            "Converts an integral in-range Decimal to Int without rounding."
        }
        "std/decimal::fromFloat" => {
            "Converts the exact finite binary64 value under an explicit DecimalContext."
        }
        "std/decimal::toFloat" => {
            "Rounds Decimal explicitly to the nearest finite binary64 value."
        }
        "std/decimal::context" => {
            "Validates a positive precision and constructs a DecimalContext."
        }
        "std/decimal::precision" => "Returns the significant-digit precision of a context.",
        "std/decimal::rounding" => "Returns the rounding mode of a context.",
        "std/decimal::divideExact" => {
            "Divides Decimals only when the exact result has a finite decimal expansion."
        }
        "std/decimal::divide" => {
            "Divides Decimals using explicit significant-digit precision and rounding."
        }
        "std/decimal::quantize" => {
            "Rounds a Decimal to an explicit decimal scale and rounding mode."
        }
        "std/big-int::BigInt" => "Opaque arbitrary-precision signed integer value.",
        "std/big-int::BigIntParseError" => {
            "Describes an invalid BigInt text or radix without a magnitude limit."
        }
        "std/big-int::EmptyBigInt" => "Reports an empty BigInt input.",
        "std/big-int::InvalidBigIntRadix" => {
            "Reports a BigInt radix outside the inclusive range 2 through 36."
        }
        "std/big-int::InvalidBigIntDigit" => {
            "Reports the first invalid BigInt digit at a UTF-8 byte offset."
        }
        "std/big-int::BigIntDivisionError" => {
            "Describes checked BigInt division or remainder by zero."
        }
        "std/big-int::BigIntDivisionByZero" => "Reports a zero BigInt divisor.",
        "std/big-int::BigIntPowerError" => "Describes a checked negative BigInt exponent.",
        "std/big-int::NegativeBigIntExponent" => "Reports a negative Int exponent.",
        "std/big-int::BigIntConversionError" => {
            "Describes a BigInt that cannot be narrowed to Int exactly."
        }
        "std/big-int::BigIntOutsideIntRange" => {
            "Reports a BigInt outside the safe Int range."
        }
        "std/big-int::parse" => "Parses canonical decimal text into an exact BigInt.",
        "std/big-int::parseRadix" => "Parses signed BigInt text in radix 2 through 36.",
        "std/big-int::format" => "Formats a BigInt as canonical decimal text.",
        "std/big-int::formatRadix" => "Formats a BigInt in radix 2 through 36.",
        "std/big-int::fromInt" => "Converts Int to BigInt exactly.",
        "std/big-int::toInt" => "Narrows BigInt to Int with a typed range failure.",
        "std/big-int::checkedDivide" => {
            "Divides exactly represented BigInts or returns a typed zero-divisor failure."
        }
        "std/big-int::checkedRemainder" => {
            "Computes truncating BigInt remainder or returns a typed zero-divisor failure."
        }
        "std/big-int::checkedPower" => {
            "Raises a BigInt by a non-negative Int using exact exponentiation."
        }
        "std/big-int::abs" => "Returns the exact non-negative magnitude of a BigInt.",
        "std/big-int::sign" => "Returns minus one, zero, or one for a BigInt.",
        "std/bytes::Byte" => "Opaque unsigned 8-bit value in the inclusive range 0 through 255.",
        "std/bytes::Bytes" => "Immutable sequence of bytes with explicit copy boundaries.",
        "std/bytes::ByteError" => "Describes an Int that cannot be represented as a Byte.",
        "std/bytes::BytesSliceError" => "Describes an invalid half-open Bytes slice range.",
        "std/bytes::byte" => "Validates an Int and converts it to an opaque Byte.",
        "std/bytes::toInt" => "Converts a Byte to its Int value.",
        "std/bytes::empty" => "Creates an empty immutable Bytes value.",
        "std/bytes::singleton" => "Creates Bytes containing exactly one Byte.",
        "std/bytes::fromArray" => "Copies an Array of Byte values into immutable Bytes.",
        "std/bytes::fromInts" => "Validates Int values in order and copies them into Bytes.",
        "std/bytes::toArray" => "Copies Bytes into an Array of Byte values.",
        "std/bytes::toInts" => "Copies Bytes into an Array of Int values.",
        "std/bytes::slice" => "Returns a validated half-open slice without exposing mutation.",
        "std/bytes::copy" => "Creates an independent copy of Bytes.",
        "std/bytes/hex::HexDecodeError" => {
            "Describes an invalid hexadecimal text input with a UTF-8 byte position."
        }
        "std/bytes/hex::OddHexLength" => {
            "Reports an odd hexadecimal input length measured in UTF-8 bytes."
        }
        "std/bytes/hex::InvalidHexDigit" => {
            "Reports the UTF-8 byte offset of the first non-hexadecimal digit."
        }
        "std/bytes/hex::encode" => "Encodes Bytes as canonical lowercase hexadecimal text.",
        "std/bytes/hex::decode" => {
            "Decodes ASCII hexadecimal text or reports the first typed failure."
        }
        "std/bytes/base64::Base64DecodeError" => {
            "Describes a strict RFC 4648 Base64 decoding failure."
        }
        "std/bytes/base64::InvalidBase64Length" => {
            "Reports an invalid Base64 input length measured in UTF-8 bytes."
        }
        "std/bytes/base64::InvalidBase64Digit" => {
            "Reports the UTF-8 byte offset of the first invalid Base64 digit."
        }
        "std/bytes/base64::InvalidBase64Padding" => {
            "Reports the UTF-8 byte offset of invalid Base64 padding."
        }
        "std/bytes/base64::NonCanonicalBase64Bits" => {
            "Reports non-zero unused bits in the final Base64 sextet."
        }
        "std/bytes/base64::encode" => {
            "Encodes Bytes as canonical padded RFC 4648 Base64 text."
        }
        "std/bytes/base64::decode" => {
            "Strictly decodes canonical padded RFC 4648 Base64 text."
        }
        "std/bytes/base64::encodeUrl" => {
            "Encodes Bytes as canonical unpadded URL-safe Base64 text."
        }
        "std/bytes/base64::decodeUrl" => {
            "Strictly decodes canonical unpadded URL-safe Base64 text."
        }
        "std/text::Utf8DecodeError" => "Reports the byte offset of the first invalid UTF-8 sequence.",
        "std/text::encodeUtf8" => "Encodes String as UTF-8 Bytes.",
        "std/text::decodeUtf8" => "Strictly decodes UTF-8 or reports the first invalid byte offset.",
        "std/text::decodeUtf8Lossy" => "Decodes UTF-8 and replaces invalid sequences.",
        "std/json::Json" => "Exact JSON value with Decimal numbers and ordered object fields.",
        "std/json::Decoder" => "Pure Json decoder that reports a typed path-aware DecodeError.",
        "std/json::Encoder" => "Pure function that encodes a value as Json.",
        "std/json::DecodeError" => "Reports the root-to-leaf path and kind of a decode failure.",
        "std/json::JsonParseError" => "Reports invalid syntax or a duplicate object field.",
        "std/json::JsonReadError" => "Distinguishes JSON syntax failure from value decode failure.",
        "std/json::parse" => "Parses RFC 8259 JSON with exact Decimal numbers and duplicate-field rejection.",
        "std/json::stringify" => "Writes compact deterministic JSON with minimal escaping.",
        "std/json::fromUnknown" => "Copies an unchecked TypeScript value into Json when it runs, and fails with the path of a value that JSON cannot hold.",
        "std/json::encodeString" => "Encodes a value through its selected JsonEncode dictionary.",
        "std/json::decodeString" => "Parses and decodes text through its selected JsonDecode dictionary.",
        "std/json::field" => "Decodes a required object field and prepends its path segment on failure.",
        "std/json::optionalField" => "Decodes an object field as Maybe and accepts only a missing field as Nothing.",
        "std/json::index" => "Decodes one array position and prepends its index on failure.",
        "std/json::array" => "Decodes every JSON array element in source order.",
        "std/json::record" => {
            "Decodes a declared homogeneous object field set and rejects unknown fields."
        }
        "std/json::oneOf" => "Tries decoders in order and returns the first successful result.",
        "std/json::map" => "Transforms a successful decoder result.",
        "std/json::flatMap" => "Selects a following decoder from a successful decoder result.",
        "std/web/html::head" => "Creates the metadata container for a typed document.",
        "std/clock::now" => "Reads the current monotonic clock instant through Clock Effect.",
        "std/http::Method" => "Opaque validated HTTP request method.",
        "std/http::Status" => "Opaque validated HTTP response status.",
        "std/http::Headers" => "Immutable ordered HTTP header collection.",
        "std/http::HttpUrl" => "Normalized absolute HTTP or HTTPS URL.",
        "std/http::Request" => "Immutable HTTP request head without a body.",
        "std/http::Response" => "Small HTTP response with an immutable Bytes body.",
        "std/http::HttpBodyLimit" => "Positive response body byte limit.",
        "std/http::HttpBuildError" => "Typed validation failure while building an HTTP value.",
        "std/http::HttpError" => "Typed HTTP transport, protocol, or body failure.",
        "std/http::get" => "The standard GET Method value.",
        "std/http::head" => "The standard HEAD Method value.",
        "std/http::post" => "The standard POST Method value.",
        "std/http::put" => "The standard PUT Method value.",
        "std/http::patch" => "The standard PATCH Method value.",
        "std/http::delete" => "The standard DELETE Method value.",
        "std/http::options" => "The standard OPTIONS Method value.",
        "std/http::connect" => "The standard CONNECT Method value.",
        "std/http::trace" => "The standard TRACE Method value.",
        "std/http::customMethod" => "Validates an uppercase custom HTTP method token.",
        "std/http::methodText" => "Reads the text of a validated HTTP Method.",
        "std/http::status" => "Validates an HTTP status code from 100 through 999.",
        "std/http::statusCode" => "Reads the Int code of a validated HTTP Status.",
        "std/http::parseUrl" => "Parses and normalizes an absolute HTTP or HTTPS URL.",
        "std/http::renderUrl" => "Renders a normalized HttpUrl.",
        "std/http::emptyHeaders" => "The empty immutable Headers value.",
        "std/http::appendHeader" => "Validates and appends one HTTP header field.",
        "std/http::setHeader" => "Replaces a header field at its first ordered position.",
        "std/http::removeHeader" => "Removes every case-insensitive occurrence of a header.",
        "std/http::request" => "Builds an immutable request head from Method and HttpUrl.",
        "std/http::sendBytes" => "Sends an explicit Bytes body through HttpClient.",
        "std/http::sendEmpty" => "Sends an explicit empty body through HttpClient.",
        "std/http::responseStatus" => "Reads the validated status of a small response.",
        "std/http::responseHeaders" => "Copies the immutable headers of a small response.",
        "std/http::responseBody" => "Copies the immutable Bytes body of a small response.",
        "std/http::errorMessage" => "Reads the message carried by an HTTP client failure.",
        identity if identity.ends_with("::toArray") => {
            "Copies the List elements into an Array in source order."
        }
        identity if identity.ends_with("::toList") => {
            "Copies the Array elements into a persistent List in source order."
        }
        identity if identity.ends_with("::filter") => {
            "Keeps collection elements whose predicate returns True."
        }
        identity if identity.ends_with("::filterMap") => {
            "Transforms collection elements and drops Nothing results."
        }
        identity if identity.ends_with("::flatMap") => {
            "Transforms each element to a collection and flattens the results."
        }
        identity if identity.ends_with("::find") => {
            "Returns the first matching element, or Nothing when none matches."
        }
        identity if identity.ends_with("::take") => {
            "Returns at most the requested number of leading elements."
        }
        identity if identity.ends_with("::drop") => {
            "Returns the elements after skipping the requested leading count."
        }
        identity if identity.ends_with("::append") => {
            "Appends the suffix after the collection values."
        }
        identity if identity.ends_with("::concat") => {
            "Flattens one level of nested collections in source order."
        }
        identity if identity.ends_with("::reverse") => {
            "Returns the collection elements in reverse order."
        }
        identity if identity.ends_with("::length") => {
            "Returns the number of elements in the collection."
        }
        identity if identity.ends_with("::isEmpty") => {
            "Returns whether the collection contains no elements."
        }
        identity if identity.ends_with("::get") => {
            "Returns the indexed element, or Nothing when the index is invalid."
        }
        identity if identity.ends_with("::head") => {
            "Returns the first element, or Nothing for an empty collection."
        }
        identity if identity.ends_with("::tail") => {
            "Returns all elements after the first, or Nothing for an empty collection."
        }
        "std/prelude::join" => "Joins a reducible collection of strings with a separator.",
        "std/prelude::sum" => "Adds every element of a reducible collection from zero.",
        "std/prelude::product" => "Multiplies every element of a reducible collection from one.",
        "std/prelude::combine" => "Combines a reducible collection using its Monoid instance.",
        "std/prelude::any" => "Returns true at the first element accepted by the predicate.",
        "std/prelude::all" => "Returns false at the first element rejected by the predicate.",
        "std/prelude::reduce" => "Folds a reducible collection into one accumulated value.",
        "std/validation::Validation" => "Independent validation with a Valid value or a non-empty, source-ordered collection of errors.",
        "std/validation::Valid" | "std/validation::valid" => "Constructs a successful Validation value.",
        "std/validation::Invalid" | "std/validation::invalidMany" => "Constructs an invalid result from a NonEmptyList, preserving error order.",
        "std/validation::invalid" => "Constructs an invalid result containing one error.",
        "std/validation::fromEither" => "Explicitly converts Left to one error and Right to Valid.",
        "std/validation::toEither" => "Explicitly converts Invalid to Left containing all errors, or Valid to Right.",
        "std/regex::Regex" => "Opaque compiled portable regular expression with pinned Unicode semantics.",
        "std/regex::RegexCompileErrorKind" => "Classifies a portable regular-expression compile failure.",
        "std/regex::RegexCompileError" => "Reports a compile failure at a UTF-8 byte offset in the pattern.",
        "std/regex::RegexOptions" => "Controls case folding, multiline anchors, and dot-newline matching.",
        "std/regex::RegexSpan" => "Half-open UTF-8 byte span in the searched text.",
        "std/regex::RegexCapture" => "Captured source text together with its UTF-8 byte span.",
        "std/regex::RegexMatch" => "A leftmost match with ordered and named captures.",
        "std/regex::UnexpectedRegexEnd" => "Reports a pattern that ends before its syntax is complete.",
        "std/regex::UnexpectedRegexToken" => "Reports an unexpected pattern character.",
        "std/regex::InvalidRegexEscape" => "Reports an invalid or incomplete regular-expression escape.",
        "std/regex::InvalidRegexRange" => "Reports an invalid character-class range.",
        "std/regex::InvalidRegexQuantifier" => "Reports a malformed or misplaced quantifier.",
        "std/regex::DuplicateCaptureName" => "Reports a repeated named-capture identifier.",
        "std/regex::UnsupportedRegexFeature" => "Reports syntax intentionally excluded from the portable Regex contract.",
        "std/regex::defaultOptions" => "Returns the portable Regex defaults with every option disabled.",
        "std/regex::compile" => "Compiles a portable pattern or returns a typed error without throwing.",
        "std/regex::compileWith" => "Compiles a portable pattern using explicit RegexOptions.",
        "std/regex::isMatch" => "Reports whether the leftmost-first engine finds a match.",
        "std/regex::find" => "Returns the first leftmost match and its UTF-8 byte spans.",
        "std/regex::findAll" => "Returns non-overlapping matches and advances one scalar after an empty match.",
        "std/regex::split" => "Splits text at non-overlapping portable Regex matches.",
        "std/regex::replaceAll" => "Replaces every match with literal text; capture markers are not expanded.",
        "std/regex::replaceAllWith" => "Replaces matches by invoking a callback in source order.",
        "std/regex::escape" => "Escapes text so it denotes a literal portable Regex fragment.",
        "std/maybe::withDefault" => "Selects the fallback for Nothing, or the Just payload. Arguments are strict.",
        "std/maybe::orElse" => "Selects the fallback Maybe for Nothing, preserving an existing Just.",
        "std/maybe::sequence" | "std/either::sequence" => "Traverses wrapped values with identity, preserving source shape and order.",
        "std/maybe::traverse" | "std/either::traverse" => "Uses the source Traversable and the module's Applicative without a separate traversal implementation.",
        "std/either::mapLeft" => "Transforms only the Left payload.",
        "std/either::mapRight" => "Transforms only the Right payload using the standard Functor instance.",
        "std/either::bimap" => "Transforms the selected Left or Right branch once.",
        "std/either::fold" => "Eliminates Either by calling only the selected branch function.",
        "std/either::swap" => "Exchanges Left and Right without changing the payload.",
        "std/collection::reduceUntil" => {
            "Folds an Iterable in source order until Done; does not pull the remaining elements."
        }
        "std/collection::ReduceStep" => "Pure reduction control: Next continues and Done stops.",
        "std/collection::Next" => "Continues reduction with the new accumulator.",
        "std/collection::Done" => "Stops reduction immediately with the final result.",
        "std/prelude::forEach" => {
            "Runs one Effect for every value exposed by an Iterable instance."
        }
        "std/prelude::unfold" => "Builds a lazy Iterator from an initial state and step function.",
        "std/prelude::next" => "Reads the next Iterator value and its remaining Iterator.",
        "std/prelude::identity" => "Returns its argument unchanged.",
        "std/prelude::const" => "Returns the first argument and ignores the second.",
        "std/prelude::compose" => {
            "Composes two functions: `compose f g x` is `f (g x)`."
        }
        "std/prelude::flip" => "Calls a two-argument function with its arguments swapped.",
        "std/prelude::Js.nullableToMaybe" => {
            "Turns a nullable TypeScript value into Maybe: null and undefined become Nothing."
        }
        "std/prelude::Js.nullOrToMaybe" => {
            "Turns a TypeScript value that may be null into Maybe: null becomes Nothing."
        }
        "std/prelude::Js.undefinedOrToMaybe" => {
            "Turns a TypeScript value that may be undefined into Maybe: undefined becomes Nothing."
        }
        "std/prelude::Js.maybeToNullOr" => {
            "Turns Maybe into a TypeScript value: Nothing becomes null."
        }
        "std/prelude::Js.maybeToUndefinedOr" => {
            "Turns Maybe into a TypeScript value: Nothing becomes undefined."
        }
        "std/prelude::todo" => {
            "Placeholder for an unfinished expression; a module that uses it does not build."
        }
        "std/prelude::Functor::map" => {
            "Transforms the value inside a Functor without changing its shape."
        }
        "std/prelude::Applicative::pure" => "Lifts a value into an Applicative context.",
        "std/prelude::Applicative::apply" => "Applies a function inside an Applicative context.",
        "std/prelude::Monad::flatMap" => {
            "Sequences a Monad with a value-dependent next computation."
        }
        "std/prelude::Semigroup::append" => "Associatively combines two values.",
        "std/prelude::Monoid::empty" => "Returns the identity value for a Monoid.",
        "std/prelude::Eq::eq" => "Tests two values with the selected Eq instance.",
        "std/prelude::Ord::compare" => "Compares two values with the selected total ordering.",
        "std/prelude::Hash::hash" => "Computes the hash defined by the selected Hash instance.",
        "std/prelude::Zero::zero" => "Returns the numeric zero for the selected type.",
        "std/prelude::One::one" => "Returns the numeric one for the selected type.",
        "std/prelude::Iterable::iterate" => "Creates an Iterator over a collection.",
        "std/prelude::Reducible::reduce" => {
            "Folds a reducible collection into one accumulated value."
        }
        "std/prelude::Traversable::traverse" => {
            "Traverses a Functor with an Applicative effect while preserving its shape."
        }
        identity
            if matches!(
                identity,
                "std/prelude::Add::add"
                    | "std/prelude::Sub::sub"
                    | "std/prelude::Mul::mul"
                    | "std/prelude::Div::div"
                    | "std/prelude::Rem::rem"
                    | "std/prelude::Pow::pow"
            ) =>
        {
            "Applies the selected arithmetic trait instance."
        }
        "std/prelude::Sum" => "Selects addition through a nominal wrapper; Monoid requires Zero and homogeneous Add evidence.",
        "std/prelude::Product" => "Selects multiplication through a nominal wrapper; Monoid requires One and homogeneous Mul evidence.",
        "std/prelude::Maybe" => "Represents an optional value as Nothing or Just.",
        "std/prelude::Either" => "Represents either a typed failure or a success value.",
        "std/prelude::Ordering" => {
            "Represents a total comparison result as Less, Equal, or Greater."
        }
        "std/prelude::Task" => {
            "Transparent alias for an Effect with no environment and no recoverable failure."
        }
        "std/prelude::Nothing" => "Constructs an empty Maybe value.",
        "std/prelude::Just" => "Constructs a present Maybe value.",
        "std/prelude::Left" => "Constructs the failure side of Either.",
        "std/prelude::Right" => "Constructs the success side of Either.",
        "std/prelude::Less" => "Constructs the less-than Ordering result.",
        "std/prelude::Equal" => "Constructs the equal Ordering result.",
        "std/prelude::Greater" => "Constructs the greater-than Ordering result.",
        "std/prelude::println" => "Writes text followed by a newline through Console.",
        "std/prelude::print" => "Writes text through Console without adding a newline.",
        "std/prelude::printValue" => {
            "Renders a value through its Show instance and writes it through Console."
        }
        "std/prelude::readLine" => "Reads one optional line through Stdin.",
        "std/effect::LoopControl" => "Normal-success control for sequential Effect traversal: Continue or Break.",
        "std/effect::forEachUntil" => "Runs cold actions sequentially in Iterable order, stopping successfully at Break without pulling the next element.",
        "std/effect::succeed" => "Creates an Effect that succeeds with a value.",
        "std/effect::fail" => "Creates an Effect that fails with a typed error.",
        "std/effect::mapError" => {
            "Transforms an Effect failure while preserving its success value."
        }
        "std/effect::fromEither" => {
            "Lifts Either into Effect without performing an external operation."
        }
        "std/effect::defer" => "Defers construction of a cold Effect until each execution.",
        "std/effect::recover" => {
            "Recovers a typed Effect failure without catching defects or cancellation."
        }
        "std/effect::provide" => "Runs an Effect with a fixed environment.",
        "std/effect::service" => "Selects one value from the execution environment.",
        "std/effect::provideSome" => {
            "Projects an outer environment into the environment required by an Effect."
        }
        "std/effect::attempt" => {
            "Moves typed failure into Either while preserving defects and cancellation."
        }
        "std/effect::fromMaybe" => "Lifts Maybe into Effect with an explicit missing-value error.",
        "std/effect::timeout" => "Applies a Clock-backed timeout and returns Maybe on expiry.",
        "std/effect::timeoutFail" => {
            "Applies a Clock-backed timeout with an explicit typed failure on expiry."
        }
        "std/effect::retry" => "Retries typed failures according to a Schedule and Clock.",
        "std/effect::repeat" => "Repeats successes according to a Schedule and Clock.",
        "std/effect::recurs" => "Builds a zero-delay Schedule with a bounded number of reruns.",
        "std/effect::spaced" => "Builds a fixed-delay Schedule with bounded reruns.",
        "std/effect::whileInput" => "Builds a Schedule that continues while a predicate is true.",
        "std/ref::make" => "Creates a fresh Effect-local mutable Ref.",
        "std/ref::get" => "Reads the current Ref value atomically.",
        "std/ref::set" => "Replaces the current Ref value atomically.",
        "std/ref::update" => "Updates a Ref with one pure atomic callback.",
        "std/ref::modify" => "Returns a result and updates a Ref in one atomic callback.",
        "std/time::zeroDuration" => "Returns the exact zero-nanosecond Duration.",
        "std/time::nanoseconds" => "Validates an Int as a nanosecond Duration.",
        "std/time::milliseconds" => "Converts exact milliseconds into Duration.",
        "std/time::seconds" => "Converts exact seconds into Duration.",
        "std/time::minutes" => "Converts exact minutes into Duration.",
        "std/time::hours" => "Converts exact hours into Duration.",
        "std/time::toNanoseconds" => "Returns a Duration's integer nanosecond count.",
        "std/time::addDuration" => "Adds two Duration values with range validation.",
        "std/time::durationBetween" => "Measures the Duration from an earlier Instant to a later one.",
        "std/clock::sleep" => "Waits for a Duration through the Clock Effect capability.",
        "std/web/dom::app" => "Mounts a typed state-update-view application into a DOM target.",
        "std/web/html::renderToString" => "Renders typed HTML to an escaped fragment string.",
        "std/web/html::renderDocument" => "Renders typed HTML as a complete document string.",
        "std/web/html::style" => "Validates and converts a style record into inline Style.",
        "std/web/html::Tag" => "Validated opaque name for a custom HTML element.",
        "std/web/html::Attribute" => "Validated opaque custom HTML attribute name and value.",
        "std/web/html::WebUrl" => "Validated opaque URL for security-sensitive HTML attributes.",
        "std/web/html::HtmlBuildError" => {
            "Describes a rejected custom HTML value or unsafe Web URL."
        }
        "std/web/html::LinkTarget" => "Chooses where an anchor opens its link.",
        "std/web/html::SameContext" => "Opens the link in the current browsing context.",
        "std/web/html::NewContext" => {
            "Opens the link in a new browsing context and adds noopener to rel."
        }
        "std/web/html::customTag" => "Validates a custom-element name into an opaque Tag.",
        "std/web/html::attribute" => {
            "Validates a custom, data, or ARIA attribute without bypassing escaping."
        }
        "std/web/html::parseWebUrl" => {
            "Validates a relative or allowlisted Web URL into an opaque value."
        }
        "std/web/html::custom" => "Creates a custom element from a validated Tag.",
        "std/web/html::InvalidTagName" => "Reports a rejected custom-element name.",
        "std/web/html::InvalidAttributeName" => "Reports an invalid custom attribute spelling.",
        "std/web/html::ReservedAttributeName" => {
            "Reports a custom attribute that collides with typed or runtime-owned props."
        }
        "std/web/html::UnsafeWebUrlScheme" => {
            "Reports a URL rejected for its scheme, credentials, or control characters."
        }
        "std/web/html::html" => "Creates the root html element for a typed document.",
        "std/web/html::body" => "Creates the document body container.",
        "std/web/html::title" => "Creates the document title element.",
        "std/web/html::meta" => "Creates a void metadata element without children.",
        "std/web/html::link" => "Creates a void external-resource link element without children.",
        "std/web/html::header" => "Creates introductory content for a page or section.",
        "std/web/html::footer" => "Creates footer content for a page or section.",
        "std/web/html::nav" => "Creates a navigation section.",
        "std/web/html::article" => "Creates a self-contained article section.",
        "std/web/html::aside" => "Creates content related to the surrounding section.",
        "std/web/html::h3" | "std/web/html::h4" | "std/web/html::h5" | "std/web/html::h6" => {
            "Creates a typed document heading."
        }
        "std/web/html::strong" => "Creates strongly emphasized text.",
        "std/web/html::em" => "Creates emphasized text.",
        "std/web/html::small" => "Creates secondary or fine-print text.",
        "std/web/html::code" => "Creates an inline code fragment.",
        "std/web/html::pre" => "Creates preformatted text.",
        "std/web/html::blockquote" => "Creates a block quotation.",
        "std/web/html::ul" => "Creates an unordered list.",
        "std/web/html::ol" => "Creates an ordered list.",
        "std/web/html::li" => "Creates a list item.",
        "std/web/html::br" => "Creates a void line-break element without children.",
        "std/web/html::hr" => "Creates a void thematic-break element without children.",
        "std/web/html::a" => "Creates a hyperlink with typed navigation props.",
        "std/web/html::img" => "Creates a void image element with required source and alt text.",
        "std/web/html::picture" => "Creates a responsive image container.",
        "std/web/html::source" => "Creates a void media source element without children.",
        "std/web/html::video" => "Creates a video media element.",
        "std/web/html::audio" => "Creates an audio media element.",
        "std/web/html::InputEvent" => {
            "Immutable text-input snapshot containing only the current String value."
        }
        "std/web/html::ChangeEvent" => {
            "Immutable form-control snapshot containing value and optional checked state: Just for checkbox/radio, Nothing for value controls."
        }
        "std/web/html::KeyboardEvent" => {
            "Immutable keyboard snapshot containing key identity, repeat state, and modifier keys."
        }
        "std/web/html::MouseEvent" => {
            "Immutable mouse snapshot containing button, coordinates, and modifier keys."
        }
        "std/web/html::PointerEvent" => {
            "Immutable pointer snapshot distinguishing mouse, touch, and pen input."
        }
        "std/web/html::WheelEvent" => {
            "Immutable wheel snapshot containing deltas, mode, coordinates, and modifiers."
        }
        "std/web/html::ScrollEvent" => {
            "Immutable scroll snapshot containing the current element offsets."
        }
        "std/web/html::EventAction" => {
            "Explicit event outcome describing dispatch, default prevention, and propagation control."
        }
        "std/web/html::IgnoreEvent" => "Ignores an event without dispatch or browser control.",
        "std/web/html::Dispatch" => "Dispatches an Action without controlling the browser event.",
        "std/web/html::DispatchPreventDefault" => {
            "Prevents the browser default before dispatching an Action."
        }
        "std/web/html::DispatchStopPropagation" => {
            "Stops event propagation before dispatching an Action."
        }
        "std/web/html::DispatchPreventDefaultAndStop" => {
            "Prevents the browser default and stops propagation before dispatching an Action."
        }
        "std/web/dom::capturePointer" => {
            "Captures a live pointer on an explicit DOM target through Effect."
        }
        "std/web/dom::releasePointer" => {
            "Releases a captured pointer on an explicit DOM target through Effect."
        }
        "std/web/dom::measure" => {
            "Snapshots an element bounding rectangle through the DOM capability."
        }
        "std/web/dom::observeResize" => {
            "Observes element geometry with an explicit disposable resource lifecycle."
        }
        "std/web/html::form" => {
            "Creates a typed form whose onSubmit message prevents native page reload."
        }
        "std/web/html::label" => "Creates a label connected through the htmlFor prop.",
        "std/web/html::input" => {
            "Creates a controlled input with typed input and change event snapshots."
        }
        "std/web/html::textarea" => {
            "Creates a controlled textarea with typed input and change snapshots."
        }
        "std/web/html::select" => {
            "Creates a typed selection control using the shared change snapshot."
        }
        "std/web/html::option" => "Creates an option for a typed selection control.",
        "std/web/html::fieldset" => "Groups related controls in a typed form.",
        "std/web/html::legend" => "Creates a caption for a fieldset.",
        "std/web/html::table" => "Creates a typed data table.",
        "std/web/html::thead" => "Groups header rows in a typed data table.",
        "std/web/html::tbody" => "Groups body rows in a typed data table.",
        "std/web/html::tfoot" => "Groups footer rows in a typed data table.",
        "std/web/html::tr" => "Creates a row in a typed data table.",
        "std/web/html::th" => "Creates a header cell with typed span props.",
        "std/web/html::td" => "Creates a data cell with typed span props.",
        "std/web/html::caption" => "Creates a caption for a typed data table.",
        "std/web/html::details" => "Creates a disclosure element with typed open state.",
        "std/web/html::summary" => "Creates the visible summary for a disclosure element.",
        "std/web/html::dialog" => "Creates a dialog element with typed open state.",
        "std/signal::map" => "Derives a Signal by transforming each current value.",
        "std/signal::make" => "Creates a mutable Signal inside Effect.",
        _ => return None,
    })
}

fn module_description(module: &str, export: &InterfaceExport) -> &'static str {
    match (module, export.namespace.as_str()) {
        ("std/number", "value") => "Selects an explicit numeric rounding mode.",
        ("std/number", _) => "Type from the shared numeric rounding surface.",
        ("std/int", "value") => {
            "Parses, formats, or computes with Int under the safe integer contract."
        }
        ("std/int", _) => "Type from the checked safe integer surface.",
        ("std/math", _) => {
            "Pure portable mathematics on Float; angles are radians and atan2 takes y then x."
        }
        ("std/float", "value") => {
            "Parses, formats, classifies, or explicitly converts an IEEE 754 Float."
        }
        ("std/float", _) => "Type from the explicit Float conversion surface.",
        ("std/decimal", "value") => {
            "Parses, converts, or computes exact decimals with explicit rounding."
        }
        ("std/decimal", _) => "Type from the exact arbitrary-precision decimal surface.",
        ("std/web/html", "value") => {
            "Creates or renders typed HTML through the standard HTML surface."
        }
        ("std/web/html", _) => "Type or trait from the standard HTML surface.",
        ("std/web/svg", "value") => {
            "Creates a pure namespaced SVG scene or explicitly bridges it to Html."
        }
        ("std/web/svg", _) => "Type from the standard SVG scene surface.",
        ("std/web/dom", "value") => {
            "Runs typed browser DOM behavior through the standard DOM surface."
        }
        ("std/web/dom", _) => "Type from the standard DOM capability surface.",
        ("std/signal", "value") => {
            "Creates or transforms reactive values through the standard Signal surface."
        }
        ("std/signal", _) => "Type from the standard Signal surface.",
        ("std/effect", "value") => "Builds or transforms a cold standard Effect value.",
        ("std/effect", _) => "Type from the standard Effect control surface.",
        ("std/ref", "value") => "Performs an atomic operation on a standard Ref.",
        ("std/ref", _) => "Type from the standard mutable Ref surface.",
        ("std/clock", "value") => "Reads or waits through the standard Clock capability.",
        ("std/clock", _) => "Type from the standard Clock capability surface.",
        ("std/time", "value") => "Constructs or computes with standard time values.",
        ("std/time", _) => "Type from the standard time surface.",
        ("std/http", "value") => {
            "Performs HTTP client operations through the standard HttpClient capability."
        }
        ("std/http", _) => "Type from the standard HTTP client capability surface.",
        ("std/regex", "value") => {
            "Compiles, searches, splits, or replaces with the portable Regex engine."
        }
        ("std/regex", _) => "Type from the portable Regex surface.",
        _ => "Compiler-owned standard library symbol.",
    }
}

fn argument_ranges(arguments: &[TypedExpr]) -> Vec<ByteSpan> {
    arguments.iter().map(expression_origin).collect()
}

/// `range` with the parentheses written around it.
fn parenthesized(text: &str, mut range: ByteSpan) -> ByteSpan {
    while let (Some(before), Some(after)) = (text.get(..range.start), text.get(range.end..)) {
        let (before, rest) = (before.trim_end(), after.trim_start());
        if !before.ends_with('(') || !rest.starts_with(')') {
            break;
        }
        range = ByteSpan {
            start: before.len() - 1,
            end: text.len() - rest.len() + 1,
        };
    }
    range
}

/// How many arguments are written before `anchor`. The receiver of `x.f` is
/// one of them; the `x` of `x |> f` is not, since it follows the others.
fn written_before(text: &str, arguments: &[ByteSpan], anchor: usize) -> usize {
    let mut previous = 0;
    arguments
        .iter()
        .take_while(|range| {
            let piped = text
                .get(range.end..)
                .is_some_and(|rest| rest.trim_start().starts_with("|>"));
            let follows = !piped && range.end <= anchor && previous <= range.start;
            previous = range.end;
            follows
        })
        .count()
}

fn collect_typed_occurrences(
    typed: &TypedModule,
    types: &mut Vec<AnalysisTypeOccurrence>,
    calls: &mut Vec<(ByteSpan, String, Vec<ByteSpan>)>,
) {
    let mut collect = |expression: &TypedExpr| {
        if let Some(type_ref) = expression_type(expression) {
            let range = expression_origin(expression);
            if range.end > range.start {
                types.push(AnalysisTypeOccurrence {
                    range,
                    type_name: render_type(&type_ref),
                    multiline_type_name: render_document_multiline(&readable_document(&type_ref)),
                    type_document: readable_document(&type_ref),
                });
            }
        }
        match expression {
            TypedExpr::Call {
                callee,
                arguments,
                origin,
                ..
            }
            | TypedExpr::EffectInvoke {
                callee,
                arguments,
                origin,
                ..
            } => calls.push((*origin, callee.clone(), argument_ranges(arguments))),
            TypedExpr::EffectCall {
                operation,
                arguments,
                origin,
                ..
            } => calls.push((*origin, operation.clone(), argument_ranges(arguments))),
            _ => {}
        }
    };
    for declaration in &typed.declarations {
        match declaration {
            TypedDecl::Let { value, .. } => walk_expression(value, &mut collect),
            TypedDecl::Fn { body, .. } | TypedDecl::EffectFn { body, .. } => {
                walk_expression(body, &mut collect)
            }
            TypedDecl::Alias { .. } | TypedDecl::Adt { .. } | TypedDecl::Struct { .. } => {}
        }
    }
    for instance in &typed.instances {
        let crate::TypedInstanceImplementation::UserDefined { methods } = &instance.implementation
        else {
            continue;
        };
        for method in methods {
            walk_expression(&method.body, &mut collect);
        }
    }
    for declaration in &typed.declarations {
        let mut collect_pattern = |pattern: &TypedPattern| {
            let Some((range, type_ref)) = pattern_type(pattern) else {
                return;
            };
            if range.end > range.start {
                types.push(AnalysisTypeOccurrence {
                    range,
                    type_name: render_type(type_ref),
                    multiline_type_name: render_document_multiline(&readable_document(type_ref)),
                    type_document: readable_document(type_ref),
                });
            }
        };
        if let TypedDecl::Let { pattern, .. } = declaration {
            walk_pattern(pattern, &mut collect_pattern);
        }
        let expression = match declaration {
            TypedDecl::Let { value, .. } => Some(value),
            TypedDecl::Fn { body, .. } | TypedDecl::EffectFn { body, .. } => Some(body),
            TypedDecl::Alias { .. } | TypedDecl::Adt { .. } | TypedDecl::Struct { .. } => None,
        };
        if let Some(expression) = expression {
            walk_patterns(expression, &mut collect_pattern);
        }
    }
}

fn walk_expression(expression: &TypedExpr, visit: &mut impl FnMut(&TypedExpr)) {
    visit(expression);
    match expression {
        TypedExpr::Template { parts, .. } => {
            for part in parts {
                if let crate::TypedTemplatePart::Interpolation { value, .. } = part {
                    walk_expression(value, visit);
                }
            }
        }
        TypedExpr::FieldAccess { receiver, .. }
        | TypedExpr::OptionalFieldAccess { receiver, .. }
        | TypedExpr::Lambda { body: receiver, .. } => walk_expression(receiver, visit),
        TypedExpr::Call { arguments, .. }
        | TypedExpr::EffectCall { arguments, .. }
        | TypedExpr::EffectInvoke { arguments, .. }
        | TypedExpr::Tuple {
            elements: arguments,
            ..
        }
        | TypedExpr::Array {
            elements: arguments,
            ..
        }
        | TypedExpr::List {
            elements: arguments,
            ..
        } => {
            for argument in arguments {
                walk_expression(argument, visit);
            }
        }
        TypedExpr::Record { items, .. } => {
            for item in items {
                walk_expression(item.value(), visit);
            }
        }
        TypedExpr::ArrayComprehension {
            element, clauses, ..
        }
        | TypedExpr::ListComprehension {
            element, clauses, ..
        } => {
            walk_expression(element, visit);
            for clause in clauses {
                match clause {
                    TypedComprehensionClause::Generator { source, .. } => {
                        walk_expression(source, visit)
                    }
                    TypedComprehensionClause::Guard { condition, .. } => {
                        walk_expression(condition, visit)
                    }
                }
            }
        }
        TypedExpr::Binary { left, right, .. } => {
            walk_expression(left, visit);
            walk_expression(right, visit);
        }
        TypedExpr::Unary { operand, .. } => walk_expression(operand, visit),
        TypedExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            walk_expression(condition, visit);
            walk_expression(then_branch, visit);
            walk_expression(else_branch, visit);
        }
        TypedExpr::Match {
            scrutinee, arms, ..
        } => {
            walk_expression(scrutinee, visit);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    walk_expression(guard, visit);
                }
                walk_expression(&arm.body, visit);
            }
        }
        TypedExpr::Block {
            statements, result, ..
        } => {
            for statement in statements {
                let value = match statement {
                    crate::TypedBlockStatement::Let { value, .. } => value,
                    crate::TypedBlockStatement::Function { body, .. } => body,
                };
                walk_expression(value, visit);
            }
            walk_expression(result, visit);
        }
        TypedExpr::DoBlock {
            statements, result, ..
        } => {
            for statement in statements {
                let value = match statement {
                    TypedDoStatement::Effect { value }
                    | TypedDoStatement::PureLet { value, .. }
                    | TypedDoStatement::Bind { value, .. } => value,
                };
                walk_expression(value, visit);
            }
            walk_expression(result, visit);
        }
        TypedExpr::MonadDo {
            statements, result, ..
        } => {
            for statement in statements {
                let value = match statement {
                    TypedMonadDoStatement::Expression { value }
                    | TypedMonadDoStatement::PureLet { value, .. }
                    | TypedMonadDoStatement::Bind { value, .. } => value,
                };
                walk_expression(value, visit);
            }
            walk_expression(result, visit);
        }
        TypedExpr::Unit { .. }
        | TypedExpr::Integer { .. }
        | TypedExpr::Float { .. }
        | TypedExpr::String { .. }
        | TypedExpr::Char { .. }
        | TypedExpr::Boolean { .. }
        | TypedExpr::Variable { .. } => {}
    }
}

fn walk_patterns(expression: &TypedExpr, visit: &mut impl FnMut(&TypedPattern)) {
    walk_expression(expression, &mut |expression| match expression {
        TypedExpr::Match { arms, .. } => {
            for arm in arms {
                walk_pattern(&arm.pattern, visit);
            }
        }
        TypedExpr::ArrayComprehension { clauses, .. }
        | TypedExpr::ListComprehension { clauses, .. } => {
            for clause in clauses {
                if let TypedComprehensionClause::Generator { pattern, .. } = clause {
                    walk_pattern(pattern, visit);
                }
            }
        }
        TypedExpr::Block { statements, .. } => {
            for statement in statements {
                if let TypedBlockStatement::Let { pattern, .. } = statement {
                    walk_pattern(pattern, visit);
                }
            }
        }
        TypedExpr::DoBlock { statements, .. } => {
            for statement in statements {
                match statement {
                    TypedDoStatement::PureLet { pattern, .. }
                    | TypedDoStatement::Bind { pattern, .. } => walk_pattern(pattern, visit),
                    TypedDoStatement::Effect { .. } => {}
                }
            }
        }
        TypedExpr::MonadDo { statements, .. } => {
            for statement in statements {
                match statement {
                    TypedMonadDoStatement::PureLet { pattern, .. }
                    | TypedMonadDoStatement::Bind { pattern, .. } => walk_pattern(pattern, visit),
                    TypedMonadDoStatement::Expression { .. } => {}
                }
            }
        }
        _ => {}
    });
}

fn walk_pattern(pattern: &TypedPattern, visit: &mut impl FnMut(&TypedPattern)) {
    visit(pattern);
    match pattern {
        TypedPattern::Constructor {
            argument: Some(argument),
            ..
        } => walk_pattern(argument, visit),
        TypedPattern::Tuple { elements, .. } => {
            for element in elements {
                walk_pattern(element, visit);
            }
        }
        TypedPattern::Array { elements, rest, .. } | TypedPattern::List { elements, rest, .. } => {
            for element in elements {
                walk_pattern(element, visit);
            }
            if let Some(rest) = rest {
                walk_pattern(rest, visit);
            }
        }
        TypedPattern::Record { fields, .. } => {
            for field in fields {
                walk_pattern(&field.pattern, visit);
            }
        }
        TypedPattern::Integer { .. }
        | TypedPattern::String { .. }
        | TypedPattern::Char { .. }
        | TypedPattern::Boolean { .. }
        | TypedPattern::Wildcard { .. }
        | TypedPattern::Binding { .. }
        | TypedPattern::Constructor { argument: None, .. }
        | TypedPattern::Invalid { .. } => {}
    }
}

fn expression_origin(expression: &TypedExpr) -> ByteSpan {
    match expression {
        TypedExpr::Unit { origin, .. }
        | TypedExpr::Integer { origin, .. }
        | TypedExpr::Float { origin, .. }
        | TypedExpr::String { origin, .. }
        | TypedExpr::Char { origin, .. }
        | TypedExpr::Template { origin, .. }
        | TypedExpr::Boolean { origin, .. }
        | TypedExpr::Variable { origin, .. }
        | TypedExpr::FieldAccess { origin, .. }
        | TypedExpr::OptionalFieldAccess { origin, .. }
        | TypedExpr::Call { origin, .. }
        | TypedExpr::Lambda { origin, .. }
        | TypedExpr::Tuple { origin, .. }
        | TypedExpr::Array { origin, .. }
        | TypedExpr::List { origin, .. }
        | TypedExpr::Record { origin, .. }
        | TypedExpr::ArrayComprehension { origin, .. }
        | TypedExpr::ListComprehension { origin, .. }
        | TypedExpr::Binary { origin, .. }
        | TypedExpr::Unary { origin, .. }
        | TypedExpr::If { origin, .. }
        | TypedExpr::Match { origin, .. }
        | TypedExpr::EffectCall { origin, .. }
        | TypedExpr::EffectInvoke { origin, .. }
        | TypedExpr::Block { origin, .. }
        | TypedExpr::DoBlock { origin, .. }
        | TypedExpr::MonadDo { origin, .. } => *origin,
    }
}

fn expression_type(expression: &TypedExpr) -> Option<TypedType> {
    Some(match expression {
        TypedExpr::Unit { type_ref, .. }
        | TypedExpr::Integer { type_ref, .. }
        | TypedExpr::Float { type_ref, .. }
        | TypedExpr::String { type_ref, .. }
        | TypedExpr::Char { type_ref, .. }
        | TypedExpr::Template { type_ref, .. }
        | TypedExpr::Boolean { type_ref, .. }
        | TypedExpr::Variable { type_ref, .. }
        | TypedExpr::FieldAccess { type_ref, .. }
        | TypedExpr::OptionalFieldAccess { type_ref, .. }
        | TypedExpr::Call { type_ref, .. }
        | TypedExpr::Lambda { type_ref, .. }
        | TypedExpr::Tuple { type_ref, .. }
        | TypedExpr::Array { type_ref, .. }
        | TypedExpr::List { type_ref, .. }
        | TypedExpr::Record { type_ref, .. }
        | TypedExpr::ArrayComprehension { type_ref, .. }
        | TypedExpr::ListComprehension { type_ref, .. }
        | TypedExpr::Binary { type_ref, .. }
        | TypedExpr::Unary { type_ref, .. }
        | TypedExpr::If { type_ref, .. }
        | TypedExpr::Match { type_ref, .. }
        | TypedExpr::Block { type_ref, .. }
        | TypedExpr::MonadDo { type_ref, .. } => type_ref.clone(),
        TypedExpr::EffectCall { effect, .. } | TypedExpr::EffectInvoke { effect, .. } => {
            effect_type(effect)
        }
        TypedExpr::DoBlock { result, .. } => expression_type(result)?,
    })
}

fn pattern_type(pattern: &TypedPattern) -> Option<(ByteSpan, &TypedType)> {
    match pattern {
        TypedPattern::Integer {
            type_ref, origin, ..
        }
        | TypedPattern::String {
            type_ref, origin, ..
        }
        | TypedPattern::Char {
            type_ref, origin, ..
        }
        | TypedPattern::Boolean {
            type_ref, origin, ..
        }
        | TypedPattern::Wildcard { type_ref, origin }
        | TypedPattern::Binding {
            type_ref, origin, ..
        }
        | TypedPattern::Constructor {
            type_ref, origin, ..
        }
        | TypedPattern::Tuple {
            type_ref, origin, ..
        }
        | TypedPattern::Array {
            type_ref, origin, ..
        }
        | TypedPattern::List {
            type_ref, origin, ..
        }
        | TypedPattern::Record {
            type_ref, origin, ..
        } => Some((*origin, type_ref)),
        TypedPattern::Invalid { .. } => None,
    }
}

fn deduplicate_type_occurrences(types: &mut Vec<AnalysisTypeOccurrence>) {
    types.sort_by(|left, right| {
        left.range
            .start
            .cmp(&right.range.start)
            .then_with(|| left.range.end.cmp(&right.range.end))
            .then_with(|| left.type_name.cmp(&right.type_name))
    });
    types.dedup();
}

fn render_type(type_ref: &TypedType) -> String {
    render_document_compact(&readable_document(type_ref))
}

fn render_document_compact(document: &TypeDocument) -> String {
    document.render(TypeRenderOptions::default())
}

fn render_document_multiline(document: &TypeDocument) -> String {
    document.render(TypeRenderOptions {
        layout: TypeRenderLayout::Multiline,
        ..TypeRenderOptions::default()
    })
}

fn render_scheme_compact(document: &TypeSchemeDocument) -> String {
    document.render(TypeRenderOptions::default())
}

fn render_scheme_multiline(document: &TypeSchemeDocument) -> String {
    document.render(TypeRenderOptions {
        layout: TypeRenderLayout::Multiline,
        ..TypeRenderOptions::default()
    })
}

fn render_constraint_compact(constraint: &crate::TypeConstraintDocument) -> String {
    render_document_compact(&TypeDocument::Named {
        name: constraint.name.clone(),
        canonical: constraint.canonical.clone(),
        arguments: constraint.arguments.clone(),
    })
}

fn split_function(type_ref: &TypedType) -> (Vec<&TypedType>, &TypedType) {
    let mut parameters = Vec::new();
    let mut current = type_ref;
    while let TypedType::Function { parameter, result } = current {
        parameters.push(parameter.as_ref());
        current = result;
    }
    (parameters, current)
}

fn split_interface_function(type_ref: &InterfaceType) -> (Vec<&InterfaceType>, &InterfaceType) {
    let mut parameters = Vec::new();
    let mut current = type_ref;
    while let InterfaceType::Function { parameter, result } = current {
        parameters.push(parameter.as_ref());
        current = result;
    }
    (parameters, current)
}

fn effect_type(effect: &TypedEffect) -> TypedType {
    TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![
            effect.environment.clone(),
            effect.failure.clone(),
            effect.success.clone(),
        ],
    }
}

fn named(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

fn module_from_identity(identity: &str, fallback: &str) -> String {
    identity
        .split("::")
        .next()
        .filter(|module| module.contains('/'))
        .unwrap_or(fallback)
        .to_owned()
}

fn symbol_name(identity: &str) -> String {
    identity
        .rsplit_once("::")
        .map(|(_, name)| name)
        .unwrap_or(identity)
        .trim_start_matches("trait(")
        .trim_end_matches(')')
        .to_owned()
}

fn namespace_name(namespace: SymbolNamespace) -> &'static str {
    match namespace {
        SymbolNamespace::Type => "type",
        SymbolNamespace::Value => "value",
        SymbolNamespace::Trait => "trait",
        SymbolNamespace::Field => "field",
        SymbolNamespace::Module => "module",
        SymbolNamespace::Operator => "operator",
    }
}

fn kind_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Let => "let",
        SymbolKind::Function => "function",
        SymbolKind::EffectFunction => "effect-function",
        SymbolKind::TypeParameter => "type-parameter",
        SymbolKind::Parameter => "parameter",
        SymbolKind::PatternBinding => "pattern-binding",
        SymbolKind::Type => "type",
        SymbolKind::Constructor => "constructor",
        SymbolKind::Trait => "trait",
        SymbolKind::TraitMethod => "trait-method",
        SymbolKind::ModuleImport => "module-import",
        SymbolKind::Imported => "imported",
        SymbolKind::Prelude => "prelude",
        SymbolKind::Operator => "operator",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_reference_uses_canonical_prelude_trait_and_method_identities() {
        let catalog = standard_library_catalog();
        for identity in [
            "std/prelude::Eq",
            "std/prelude::Hash",
            "std/prelude::Iterable",
            "std/prelude::Reducible",
            "std/prelude::Traversable",
            "std/prelude::Add",
        ] {
            assert!(
                catalog.iter().any(|item| item.identity == identity),
                "missing {identity}"
            );
        }

        let reduce = catalog
            .iter()
            .find(|item| item.identity == "std/prelude::Reducible::reduce")
            .expect("Reducible.reduce must be in Reference");
        assert!(reduce
            .signature
            .as_deref()
            .is_some_and(|signature| signature.contains("Reducible<C, A>")));

        let traverse = catalog
            .iter()
            .find(|item| item.identity == "std/prelude::Traversable::traverse")
            .expect("Traversable.traverse must be in Reference");
        assert!(
            traverse
                .constraints
                .iter()
                .any(|value| value.starts_with("Applicative<G")),
            "{:?}",
            traverse.constraints
        );
    }

    #[test]
    fn standard_reference_covers_every_available_registry_export() {
        let surface = standard_reference_surface().expect("Reference surface must reconcile");
        assert_eq!(surface.modules.len(), 63);
        let expected_exports = seseragi_project::standard_module_registry_surface()
            .modules
            .iter()
            .filter_map(|module| module.public_interface.as_ref())
            .map(|interface| interface.exports.len())
            .sum::<usize>();
        let reference_exports = surface
            .modules
            .iter()
            .filter(|module| module.specifier != "std/prelude")
            .map(|module| module.items.len())
            .sum::<usize>();
        assert_eq!(reference_exports, expected_exports);
        assert!(surface.modules[0].items.len() > 80);
        assert_eq!(surface.modules[0].specifier, "std/prelude");
        assert!(surface
            .modules
            .iter()
            .all(|module| module.specifier != "std/http/bun"));
    }

    #[test]
    fn visible_names_include_scope_end_bindings_and_shadow_outer_names() {
        let analyze_at = |source_with_cursor: &str| {
            let cursor = source_with_cursor.find('‸').expect("cursor marker");
            let source = source_with_cursor.replacen('‸', "", 1);
            let diagnostics = seseragi_syntax::parse_diagnostics("probe.ssrg", &source);
            let resolved = crate::resolve_module("probe.ssrg", &source);
            let typed = crate::type_module("probe.ssrg", &source);
            let doc = analysis_document(diagnostics, resolved, &typed);
            let names = doc
                .visible_names(cursor)
                .into_iter()
                .map(|(name, symbol)| {
                    (
                        name.to_owned(),
                        symbol.namespace.clone(),
                        symbol.type_name.clone(),
                    )
                })
                .collect::<Vec<_>>();
            names
        };

        // Case 1: function parameter at EOF, before newline, and before `}`.
        for source in [
            "fn f customer: String -> String = cust‸",
            "fn f customer: String -> String = cust‸\nlet next: Int = 1",
            "fn f customer: String -> String = { cust‸ }",
        ] {
            let names = analyze_at(source);
            assert!(
                names
                    .iter()
                    .any(|(n, ns, _)| n == "customer" && ns == "value"),
                "{source}: {names:?}"
            );
        }
        // Outside scope, `customer` must not appear.
        let outside = analyze_at("fn f customer: String -> String = customer\nlet next: Int = ‸1");
        assert!(
            !outside.iter().any(|(n, _, _)| n == "customer"),
            "{outside:?}"
        );

        // Case 2: lambda parameter at EOF, before newline, and before `}`.
        for source in [
            "let g = \\customer: Int -> cust‸",
            "let g = \\customer: Int -> cust‸\nlet next: Int = 1",
            "let g = \\customer: Int -> { cust‸ }",
        ] {
            let names = analyze_at(source);
            assert!(
                names
                    .iter()
                    .any(|(n, ns, _)| n == "customer" && ns == "value"),
                "{source}: {names:?}"
            );
        }

        // Case 3: match arm binding at end of branch, and not in sibling branch.
        let match_src = "type Pet =\n  | Cat\n  | Dog Int\n\nfn f p: Pet -> Int = match p {\n  Cat -> 0\n  Dog inner -> inn‸\n}";
        let names = analyze_at(match_src);
        assert!(
            names.iter().any(|(n, ns, _)| n == "inner" && ns == "value"),
            "{names:?}"
        );
        let sibling_src = "type Pet =\n  | Cat\n  | Dog Int\n\nfn f p: Pet -> Int = match p {\n  Cat -> ‸0\n  Dog inner -> inner\n}";
        let sibling_names = analyze_at(sibling_src);
        assert!(
            !sibling_names.iter().any(|(n, _, _)| n == "inner"),
            "{sibling_names:?}"
        );

        // Case 4: comprehension element and guard both see the generator binding.
        for source in [
            "let xs: Array<Int> = [item‸ + 1 | item <- [1, 2]]",
            "let xs: Array<Int> = [item | item <- [1, 2], item‸ > 1]",
        ] {
            let names = analyze_at(source);
            assert!(
                names.iter().any(|(n, ns, _)| n == "item" && ns == "value"),
                "{source}: {names:?}"
            );
        }

        // Case 5: inner binding shadows outer binding in the same namespace.
        let shadow_src = "let name: Int = 1\nfn f name: String -> String = name‸ + \"\"";
        let shadow_names = analyze_at(shadow_src)
            .into_iter()
            .filter(|(n, ns, _)| n == "name" && ns == "value")
            .collect::<Vec<_>>();
        assert_eq!(shadow_names.len(), 1, "{shadow_names:?}");
        assert_eq!(shadow_names[0].2.as_deref(), Some("String"));

        // Case 6: lambda parameter inside `let` preserves its declared type.
        let lambda_type_src = "let g = \\value: Int -> value‸ + 0";
        let value_entries = analyze_at(lambda_type_src)
            .into_iter()
            .filter(|(n, ns, _)| n == "value" && ns == "value")
            .collect::<Vec<_>>();
        assert_eq!(value_entries.len(), 1, "{value_entries:?}");
        assert_eq!(value_entries[0].2.as_deref(), Some("Int"));

        // Comprehension generator RHS sees the outer binding, not the new binding.
        let comp_rhs_src = "let x: Array<Int> = [1, 2]\nlet ys: Array<Int> = [x | x <- x‸]";
        let rhs_entries = analyze_at(comp_rhs_src)
            .into_iter()
            .filter(|(n, ns, _)| n == "x" && ns == "value")
            .collect::<Vec<_>>();
        assert_eq!(rhs_entries.len(), 1, "{rhs_entries:?}");
        assert_eq!(rhs_entries[0].2.as_deref(), Some("Array<Int>"));

        // Multi-generator comprehensions exclude later bindings from earlier clauses.
        let multi1 = analyze_at("let xs = [a + b | a <- [1‸], b <- [a]]");
        assert!(
            !multi1.iter().any(|(n, _, _)| n == "a" || n == "b"),
            "{multi1:?}"
        );
        let multi2 = analyze_at("let xs = [a + b | a <- [1], a‸ > 0, b <- [a]]");
        assert!(multi2.iter().any(|(n, ns, _)| n == "a" && ns == "value"));
        assert!(!multi2.iter().any(|(n, _, _)| n == "b"), "{multi2:?}");
        let multi3 =
            analyze_at("let b: String = \"s\"\nlet xs = [a + b | a <- [1], a‸ > 0, b <- [a]]")
                .into_iter()
                .filter(|(n, ns, _)| n == "b" && ns == "value")
                .collect::<Vec<_>>();
        assert_eq!(multi3.len(), 1, "{multi3:?}");
        assert_eq!(multi3[0].2.as_deref(), Some("String"));
        let multi4 = analyze_at("fn f x: Array<Int> -> Array<Int> = [x + y | x <- x‸, y <- [x]]");
        let x4 = multi4
            .iter()
            .filter(|(n, ns, _)| n == "x" && ns == "value")
            .collect::<Vec<_>>();
        assert_eq!(x4.len(), 1, "{x4:?}");
        assert_eq!(x4[0].2.as_deref(), Some("Array<Int>"));
        assert!(!multi4.iter().any(|(n, _, _)| n == "y"), "{multi4:?}");
    }
}
