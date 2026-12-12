//! Removes the errors that only restate another one. Once an annotation or a
//! name is reported, the types that depend on it stay undetermined, and each
//! use of such a value would fail again with a type the source never wrote.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use crate::{ResolvedModule, SymbolId, SymbolKind, TypedType};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, SurfaceDecl, SurfaceImplMember,
};

/// The errors whose types are not fully determined, noted while the
/// diagnostics are written.
pub(super) struct UndeterminedErrors {
    /// Every type name that means something wherever it is written.
    types: BTreeSet<String>,
    /// Each type parameter with the part of the source that can name it.
    type_parameters: Vec<(String, ByteSpan)>,
    /// The type names that name resolution reports, some of them qualified.
    unresolved: BTreeSet<String>,
    errors: RefCell<BTreeSet<(usize, usize, String)>>,
}

impl UndeterminedErrors {
    pub(super) fn new(resolved: &ResolvedModule) -> Self {
        let scopes = resolved
            .scopes
            .iter()
            .map(|scope| (scope.id.0, scope.origin))
            .collect::<BTreeMap<_, _>>();
        let mut types = resolved
            .imports
            .iter()
            .filter(|import| import.export.namespace == "type")
            .map(|import| import.local_name.clone())
            .collect::<BTreeSet<_>>();
        let mut type_parameters = Vec::new();
        for symbol in &resolved.symbols {
            match symbol.kind {
                SymbolKind::Type => {
                    types.insert(symbol.spelling.clone());
                }
                SymbolKind::TypeParameter => {
                    if let Some(scope) = scopes.get(&symbol.scope.0) {
                        type_parameters.push((symbol.spelling.clone(), *scope));
                    }
                }
                _ => {}
            }
        }
        Self {
            types,
            type_parameters,
            unresolved: super::resolution::unresolved_type_names(resolved)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            errors: RefCell::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn empty() -> Self {
        Self {
            types: BTreeSet::new(),
            type_parameters: Vec::new(),
            unresolved: BTreeSet::new(),
            errors: RefCell::default(),
        }
    }

    pub(super) fn note(&self, primary: ByteSpan, message_key: &str) {
        self.errors
            .borrow_mut()
            .insert((primary.start, primary.end, message_key.to_owned()));
    }

    /// Whether inference left `type_ref`, met at `at`, open: it is a hole, a
    /// name that nothing declares, or a type parameter of another declaration
    /// that no argument fixed.
    pub(super) fn is(&self, type_ref: &TypedType, at: ByteSpan) -> bool {
        match type_ref {
            TypedType::Hole => true,
            TypedType::Named { name, .. } => !self.is_declared(name, at),
            _ => false,
        }
    }

    /// Whether `type_ref` is such a type or has one inside.
    pub(super) fn contains(&self, type_ref: &TypedType, at: ByteSpan) -> bool {
        self.is(type_ref, at)
            || children(type_ref)
                .into_iter()
                .any(|child| self.contains(child, at))
    }

    /// Whether `expected` and `actual` agree everywhere else than in the types
    /// that inference left open. Two known types that only share a name, as a
    /// type parameter `Bool` and the Prelude's, do not.
    pub(super) fn only_differ_there(
        &self,
        expected: &TypedType,
        actual: &TypedType,
        at: ByteSpan,
    ) -> bool {
        (self.contains(expected, at) || self.contains(actual, at))
            && self.agree_elsewhere(expected, actual, at)
    }

    fn agree_elsewhere(&self, expected: &TypedType, actual: &TypedType, at: ByteSpan) -> bool {
        if self.is(expected, at) || self.is(actual, at) {
            return true;
        }
        let (left, right) = (children(expected), children(actual));
        have_same_constructor(expected, actual)
            && left.len() == right.len()
            && left
                .into_iter()
                .zip(right)
                .all(|(expected, actual)| self.agree_elsewhere(expected, actual, at))
    }

    fn is_declared(&self, name: &str, at: ByteSpan) -> bool {
        // Inference only opens plain names, so any other qualified name is a
        // type that name resolution found.
        (name.contains(['.', ':']) && !self.unresolved.contains(name))
            || self.types.contains(name)
            || crate::prelude::type_constructor_arity(name).is_some()
            || self
                .type_parameters
                .iter()
                .any(|(parameter, scope)| parameter == name && contains(*scope, at))
    }

    /// Drops each noted error that comes from another error in `diagnostics`.
    /// The other error always stays, so a module never loses its last one.
    pub(super) fn remove_derived(
        &self,
        resolved: &ResolvedModule,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let errors = self.errors.borrow();
        let is_noted = |diagnostic: &Diagnostic| {
            errors.contains(&(
                diagnostic.primary.start,
                diagnostic.primary.end,
                diagnostic.message_key.clone(),
            ))
        };
        if !diagnostics.iter().any(is_noted) {
            return;
        }
        let causes = diagnostics
            .iter()
            .filter(|diagnostic| {
                matches!(diagnostic.severity, DiagnosticSeverity::Error) && !is_noted(diagnostic)
            })
            .map(|diagnostic| byte_span(diagnostic.primary))
            .collect::<Vec<_>>();
        if causes.is_empty() {
            return;
        }
        let sources = TypeSources::new(resolved, causes);
        diagnostics.retain(|diagnostic| {
            !is_noted(diagnostic) || !sources.reach_cause(byte_span(diagnostic.primary))
        });
    }
}

/// Which parts of a module give a value its type. A part is a statement, a
/// function body or a function signature: its types are worked out together,
/// and the names it uses bring in the types of the parts that declare them.
struct TypeSources<'a> {
    resolved: &'a ResolvedModule,
    parts: super::aliases::InferenceParts,
    declared_at: BTreeMap<SymbolId, ByteSpan>,
    methods: Vec<(&'a str, ByteSpan)>,
    causes: Vec<ByteSpan>,
}

impl<'a> TypeSources<'a> {
    fn new(resolved: &'a ResolvedModule, causes: Vec<ByteSpan>) -> Self {
        Self {
            resolved,
            parts: super::aliases::InferenceParts::collect(resolved),
            declared_at: resolved
                .symbols
                .iter()
                .filter(|symbol| !matches!(symbol.kind, SymbolKind::Imported | SymbolKind::Prelude))
                .map(|symbol| (symbol.id, symbol.origin))
                .collect(),
            methods: resolved
                .declarations
                .iter()
                .filter_map(|declaration| match declaration {
                    SurfaceDecl::Impl { members, .. } => Some(members),
                    _ => None,
                })
                .flatten()
                .filter_map(|member| match member {
                    SurfaceImplMember::Method { method, .. } => {
                        Some((method.name.as_str(), method.name_span))
                    }
                    SurfaceImplMember::Operator { .. } => None,
                })
                .collect(),
            causes,
        }
    }

    fn part(&self, span: ByteSpan) -> Option<ByteSpan> {
        self.parts
            .spans
            .iter()
            .filter(|part| contains(**part, span))
            .min_by_key(|part| part.end - part.start)
            .copied()
    }

    /// Whether the types at `span` depend on a part that has a cause.
    fn reach_cause(&self, span: ByteSpan) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = self.part(span).into_iter().collect::<Vec<_>>();
        while let Some(part) = pending.pop() {
            if !seen.insert((part.start, part.end)) {
                continue;
            }
            if self.causes.iter().any(|cause| contains(part, *cause)) {
                return true;
            }
            pending.extend(
                self.resolved
                    .references
                    .iter()
                    .filter(|reference| contains(part, reference.origin))
                    .filter_map(|reference| self.declared_at.get(&reference.target?))
                    .filter_map(|origin| self.part(*origin)),
            );
            // Any method of that name may be the one, whichever type has it.
            pending.extend(
                self.parts
                    .member_names
                    .iter()
                    .filter(|(_, origin)| contains(part, *origin))
                    .flat_map(|(used, _)| self.methods.iter().filter(move |(name, _)| name == used))
                    .filter_map(|(_, origin)| self.part(*origin)),
            );
        }
        false
    }
}

fn children(type_ref: &TypedType) -> Vec<&TypedType> {
    match type_ref {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments.iter().collect()
        }
        TypedType::TypeFunction { body, .. } => vec![body.as_ref()],
        TypedType::Record { fields, .. } => fields.iter().map(|field| &field.type_ref).collect(),
        TypedType::Tuple { elements } => elements.iter().collect(),
        TypedType::Function { parameter, result } => vec![parameter.as_ref(), result.as_ref()],
        TypedType::RequirementMerge { operands } => operands.iter().collect(),
        TypedType::TypeFunctionParameter { .. } | TypedType::Hole => Vec::new(),
    }
}

/// Whether two types are equal apart from their children.
fn have_same_constructor(left: &TypedType, right: &TypedType) -> bool {
    match (left, right) {
        (TypedType::Named { name: left, .. }, TypedType::Named { name: right, .. }) => {
            left == right
        }
        (
            TypedType::ExternalNamed {
                canonical: left, ..
            },
            TypedType::ExternalNamed {
                canonical: right, ..
            },
        ) => left == right,
        (TypedType::Record { fields: left, .. }, TypedType::Record { fields: right, .. }) => left
            .iter()
            .map(|field| &field.name)
            .eq(right.iter().map(|field| &field.name)),
        (TypedType::TypeFunctionParameter { .. }, TypedType::TypeFunctionParameter { .. }) => {
            left == right
        }
        _ => std::mem::discriminant(left) == std::mem::discriminant(right),
    }
}

fn contains(outer: ByteSpan, inner: ByteSpan) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn byte_span(range: ByteRange) -> ByteSpan {
    ByteSpan {
        start: range.start,
        end: range.end,
    }
}
