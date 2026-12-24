//! Removes the errors that only restate another one. Once an annotation or a
//! name is reported, the types that depend on it stay undetermined, and each
//! use of such a value would fail again with a type the source never wrote.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use crate::typed::ScopedCallEvidence;
use crate::{ResolvedModule, SymbolId, SymbolKind, TypedConstraint, TypedType};
use seseragi_syntax::{
    standard_operator, ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, SurfaceDecl,
    SurfaceImplMember, SurfaceMethod, TypeParameter, TypeRef,
};

/// The constraint that no instance met, with the ones that a `where` in scope
/// meets.
type MissingInstance = (TypedConstraint, Vec<ScopedCallEvidence>);

/// The errors whose types are not fully determined, noted while the
/// diagnostics are written.
pub(super) struct UndeterminedErrors {
    /// Every type name that means something wherever it is written.
    types: BTreeSet<String>,
    /// Each type parameter with the part of the source that can name it.
    type_parameters: Vec<(String, ByteSpan)>,
    /// The type names that name resolution reports, some of them qualified.
    unresolved: BTreeSet<String>,
    /// The trait names that name resolution reports, some of them qualified.
    unresolved_traits: BTreeSet<String>,
    /// Each error with the parts of the source that its types come from.
    errors: RefCell<BTreeMap<(usize, usize, String), Vec<ByteSpan>>>,
    /// Each error that a missing trait instance causes.
    missing_instances: RefCell<BTreeMap<(usize, usize, String), MissingInstance>>,
    /// Each error of an `effect fn` with the values of its `<-` statements that
    /// are not an Effect.
    failed_binds: RefCell<BTreeMap<(usize, usize, String), Vec<ByteSpan>>>,
    /// The parameters of the lambdas that stand where no type is expected.
    unexpected_lambdas: RefCell<BTreeSet<(usize, usize)>>,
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
                // Those of an imported or a Prelude type have a canonical name,
                // and nothing in this module can name them: an `E` met here
                // is not the one of `Fiber<E, A>`.
                SymbolKind::TypeParameter if symbol.canonical.is_none() => {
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
            unresolved_traits: super::resolution::unresolved_trait_names(resolved)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            errors: RefCell::default(),
            missing_instances: RefCell::default(),
            failed_binds: RefCell::default(),
            unexpected_lambdas: RefCell::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn empty() -> Self {
        Self {
            types: BTreeSet::new(),
            type_parameters: Vec::new(),
            unresolved: BTreeSet::new(),
            unresolved_traits: BTreeSet::new(),
            errors: RefCell::default(),
            missing_instances: RefCell::default(),
            failed_binds: RefCell::default(),
            unexpected_lambdas: RefCell::default(),
        }
    }

    pub(super) fn note(&self, primary: ByteSpan, message_key: &str) {
        self.note_from(primary, message_key, vec![primary]);
    }

    /// Notes an error at `primary` whose types come from `origins`.
    pub(super) fn note_from(&self, primary: ByteSpan, message_key: &str, origins: Vec<ByteSpan>) {
        self.errors
            .borrow_mut()
            .entry((primary.start, primary.end, message_key.to_owned()))
            .or_default()
            .extend(origins);
    }

    /// Notes an error at `primary` because no instance meets `constraint`.
    /// An instance or an `operator` declared for it may have failed itself.
    pub(super) fn note_missing_instance(
        &self,
        primary: ByteSpan,
        message_key: &str,
        constraint: TypedConstraint,
        scoped: Vec<ScopedCallEvidence>,
    ) {
        self.missing_instances.borrow_mut().insert(
            (primary.start, primary.end, message_key.to_owned()),
            (constraint, scoped),
        );
    }

    /// The missing instance that `diagnostic` reports.
    pub(super) fn missing_instance(&self, diagnostic: &Diagnostic) -> Option<MissingInstance> {
        self.missing_instances
            .borrow()
            .get(&key(diagnostic))
            .cloned()
    }

    /// Notes that `diagnostic` stands in the same `effect fn` as the values
    /// `binds`, which a `<-` takes but are not an Effect.
    pub(super) fn note_beside_failed_binds(&self, diagnostic: &Diagnostic, binds: &[ByteSpan]) {
        self.failed_binds
            .borrow_mut()
            .insert(key(diagnostic), binds.to_vec());
    }

    /// Notes that no type is expected of the lambda whose `parameter` has an
    /// unresolved type. No value beside it could have given it one.
    pub(super) fn note_unexpected_lambda(&self, parameter: ByteSpan) {
        self.unexpected_lambdas
            .borrow_mut()
            .insert((parameter.start, parameter.end));
    }

    /// Whether `diagnostic` was noted, so it may follow from another error.
    pub(super) fn is_noted(&self, diagnostic: &Diagnostic) -> bool {
        let key = key(diagnostic);
        self.errors.borrow().contains_key(&key)
            || self.missing_instances.borrow().contains_key(&key)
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

    /// Whether the environment `declared` lacks nothing of `actual` apart from
    /// the types that inference left open.
    pub(super) fn only_lacks_there(
        &self,
        declared: &TypedType,
        actual: &TypedType,
        at: ByteSpan,
    ) -> bool {
        let (
            TypedType::Record {
                fields: declared_fields,
                ..
            },
            TypedType::Record {
                fields: actual_fields,
                ..
            },
        ) = (declared, actual)
        else {
            return self.is(actual, at);
        };
        (self.contains(declared, at) || self.contains(actual, at))
            && actual_fields.iter().all(|actual| {
                declared_fields.iter().any(|declared| {
                    declared.name == actual.name
                        && self.agree_elsewhere(&declared.type_ref, &actual.type_ref, at)
                })
            })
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

    /// Drops each error where a name is used that a failed `<-` binds, as
    /// `println b` after `b <- load` that lacks an argument. The name has the
    /// type of the value that is not an Effect, so the types look known.
    fn remove_uses_of_failed_binds(
        &self,
        resolved: &ResolvedModule,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let failed_binds = self.failed_binds.borrow();
        if failed_binds.is_empty() {
            return;
        }
        let sources = TypeSources::new(resolved, Vec::new());
        diagnostics.retain(|diagnostic| {
            let (Some(binds), Some(part)) = (
                failed_binds.get(&key(diagnostic)),
                sources.part(byte_span(diagnostic.primary)),
            ) else {
                return true;
            };
            let used = sources.reached(sources.parts_used_in(part));
            !binds
                .iter()
                .filter_map(|bind| sources.part(*bind))
                .any(|bind| used.contains(&bind))
        });
    }

    /// Drops each noted error that comes from another error in `diagnostics`.
    /// The other error always stays, so a module never loses its last one.
    pub(super) fn remove_derived(
        &self,
        resolved: &ResolvedModule,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        self.remove_uses_of_failed_binds(resolved, diagnostics);
        let errors = self.errors.borrow();
        if !diagnostics.iter().any(|error| self.is_noted(error)) {
            return;
        }
        let causes = diagnostics
            .iter()
            .filter(|diagnostic| {
                matches!(diagnostic.severity, DiagnosticSeverity::Error)
                    && !self.is_noted(diagnostic)
            })
            .map(|diagnostic| byte_span(diagnostic.primary))
            .collect::<Vec<_>>();
        // A missing instance follows from a cause only when its trait is a name
        // that nothing declares, or the instance that could meet it failed.
        // Either way, a later use of its result, as
        // `show a` after `let a = 1 + "x"`, follows from it: a dropped one
        // still leads there, since an `instance` has no name that a use
        // could reach it by.
        let missing_instances = self.missing_instances.borrow();
        let mut sources = TypeSources::new(resolved, causes);
        let mut derived = BTreeSet::new();
        for diagnostic in diagnostics.iter() {
            let key = key(diagnostic);
            let Some((constraint, _)) = missing_instances.get(&key) else {
                continue;
            };
            if self.unresolved_traits.contains(&constraint.name)
                || sources.declares_failed_instance(constraint)
            {
                derived.insert(key);
            }
            sources.causes.push(byte_span(diagnostic.primary));
        }
        let follows = |diagnostic: &Diagnostic, sources: &TypeSources<'_>| {
            let key = key(diagnostic);
            derived.contains(&key)
                || errors
                    .get(&key)
                    .is_some_and(|origins| sources.reach_cause(origins))
        };
        diagnostics.retain(|diagnostic| !follows(diagnostic, &sources));

        // What is left of the generic uses that nothing fixes, as in
        // `let p = pair 1`, has no other cause. It is the cause of the errors
        // where its result is used.
        let unfixed = diagnostics
            .iter()
            .filter(|diagnostic| is_unfixed_generic(diagnostic))
            .map(|diagnostic| {
                let primary = byte_span(diagnostic.primary);
                // The other operands give a generic function passed as a value
                // its type, as the source Effect in `mapError show source`.
                let user = match diagnostic.message_key.as_str() {
                    "call.value-type-unresolved" => sources.parts.whole_call(primary),
                    _ => primary,
                };
                (primary, sources.parts_used_in(user))
            })
            .collect::<Vec<_>>();
        if unfixed.is_empty() {
            return;
        }
        let uses = unfixed
            .iter()
            .map(|(_, used)| sources.reached(used.clone()))
            .collect::<Vec<_>>();
        let leads_to = |user: usize, cause: usize| {
            uses[user]
                .iter()
                .any(|part| contains(*part, unfixed[cause].0))
        };
        // Of two that use each other, neither is the one to drop.
        let causes = (0..unfixed.len())
            .filter(|user| {
                !(0..unfixed.len()).any(|cause| leads_to(*user, cause) && !leads_to(cause, *user))
            })
            .map(|index| unfixed[index].0)
            .collect::<Vec<_>>();
        sources.causes = causes;
        diagnostics.retain(|diagnostic| {
            let primary = byte_span(diagnostic.primary);
            if is_unfixed_generic(diagnostic) {
                return sources.causes.contains(&primary);
            }
            // The whole expression is at fault, so only what it uses counts,
            // not what stands beside it.
            if diagnostic.message_key == "expression.invalid" {
                return !sources.has_cause(&sources.reached(sources.parts_used_in(primary)));
            }
            self.unexpected_lambdas
                .borrow()
                .contains(&(primary.start, primary.end))
                || !follows(diagnostic, &sources)
        });
    }
}

/// Whether `diagnostic` is about a generic function whose type arguments
/// nothing fixes. Its primary span is the whole call, or the name of a
/// function passed as a value.
fn is_unfixed_generic(diagnostic: &Diagnostic) -> bool {
    matches!(
        diagnostic.message_key.as_str(),
        "call.value-type-unresolved" | "call.type-arguments-unresolved"
    )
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
                // The standard trait methods are declared nowhere in the source:
                // they have an empty span at its start.
                .filter(|symbol| symbol.origin.start < symbol.origin.end)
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
                .map(|member| match member {
                    SurfaceImplMember::Method { method, .. } => {
                        (method.name.as_str(), method.name_span)
                    }
                    SurfaceImplMember::Operator {
                        spelling,
                        spelling_span,
                        ..
                    } => (spelling.as_str(), *spelling_span),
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

    /// Whether the types at `origins` depend on a part that has a cause.
    fn reach_cause(&self, origins: &[ByteSpan]) -> bool {
        if self.causes.is_empty() {
            return false;
        }
        let parts = origins
            .iter()
            .filter_map(|origin| self.part(*origin))
            .collect();
        self.has_cause(&self.reached(parts))
    }

    fn has_cause(&self, parts: &[ByteSpan]) -> bool {
        parts.iter().any(|part| {
            self.causes.iter().any(|cause| contains(*part, *cause))
                || self.uses_failed_instance(*part)
        })
    }

    /// `pending` and every part that their types depend on.
    fn reached(&self, mut pending: Vec<ByteSpan>) -> Vec<ByteSpan> {
        let mut seen = BTreeSet::new();
        let mut reached = Vec::new();
        while let Some(part) = pending.pop() {
            if seen.insert((part.start, part.end)) {
                reached.push(part);
                pending.extend(self.parts_used_in(part));
            }
        }
        reached
    }

    /// The parts that declare the names used inside `span`.
    fn parts_used_in(&self, span: ByteSpan) -> Vec<ByteSpan> {
        let names = self
            .resolved
            .references
            .iter()
            .filter(|reference| contains(span, reference.origin))
            .filter_map(|reference| self.declared_at.get(&reference.target?))
            .filter_map(|origin| self.part(*origin));
        // Any method or operator of that name may be the one, whichever type
        // has it.
        let members = self
            .parts
            .member_names
            .iter()
            .filter(|(_, origin)| contains(span, *origin))
            .flat_map(|(used, _)| self.methods.iter().filter(move |(name, _)| name == used))
            .filter_map(|(_, origin)| self.part(*origin));
        names.chain(members).collect()
    }
}

impl TypeSources<'_> {
    /// Whether `part` uses a trait method, or its operator, of an instance
    /// whose head or signature has a cause, as `a + b` with a broken
    /// `instance Add<Box, Box, _>`. The instance may give the use its type.
    fn uses_failed_instance(&self, part: ByteSpan) -> bool {
        let functions = self
            .resolved
            .references
            .iter()
            .filter(|reference| contains(part, reference.origin))
            .filter_map(|reference| {
                let target = reference.target?;
                self.resolved.symbols.iter().find(|symbol| {
                    symbol.id == target
                        && matches!(
                            symbol.kind,
                            SymbolKind::TraitMethod | SymbolKind::Imported | SymbolKind::Prelude
                        )
                })
            })
            .map(|symbol| symbol.spelling.as_str());
        let operators = self
            .parts
            .member_names
            .iter()
            .filter(|(_, origin)| contains(part, *origin))
            .filter_map(|(name, _)| Some(standard_operator(name)?.method_name));
        let used = functions.chain(operators).collect::<BTreeSet<_>>();
        self.resolved.declarations.iter().any(|declaration| {
            matches!(declaration, SurfaceDecl::Instance { methods, span, .. }
                if methods.iter().any(|method| used.contains(method.name.as_str()))
                    && self.instance_has_cause(*span, methods))
        })
    }

    /// An error in a method body leaves the instance.
    fn instance_has_cause(&self, instance: ByteSpan, methods: &[SurfaceMethod]) -> bool {
        self.causes.iter().any(|cause| {
            contains(instance, *cause)
                && !methods.iter().any(|method| {
                    method
                        .body
                        .as_ref()
                        .is_some_and(|body| contains(body.span(), *cause))
                })
        })
    }

    /// Whether the module declares an instance that could meet `constraint`,
    /// written as `instance` or as an `operator` in an `impl`, whose head or
    /// signature has a cause. Such an instance never takes effect, so a use
    /// that needs it fails too.
    fn declares_failed_instance(&self, constraint: &TypedConstraint) -> bool {
        let selecting = crate::prelude::selecting_arguments(constraint);
        self.resolved.declarations.iter().any(|declaration| {
            let SurfaceDecl::Instance {
                type_parameters,
                trait_name,
                arguments,
                methods,
                span,
                ..
            } = declaration
            else {
                return false;
            };
            last_segment(trait_name) == last_segment(&constraint.name)
                && selecting.iter().zip(arguments).all(|(wanted, written)| {
                    may_meet(wanted, written, type_parameters)
                        || self
                            .causes
                            .iter()
                            .any(|cause| contains(super::aliases::type_ref_span(written), *cause))
                })
                && self.instance_has_cause(*span, methods)
        })
    }
}

/// Whether the instance head argument `written` may be the type `wanted`:
/// only two different type names rule it out.
fn may_meet(wanted: &TypedType, written: &TypeRef, parameters: &[TypeParameter]) -> bool {
    match (wanted, written) {
        (TypedType::Named { name: wanted, .. }, TypeRef::Named { name: written, .. }) => {
            parameters
                .iter()
                .any(|parameter| parameter.name == *written)
                || last_segment(wanted) == last_segment(written)
        }
        _ => true,
    }
}

fn last_segment(name: &str) -> &str {
    name.rsplit(['.', ':']).next().unwrap_or(name)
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

fn key(diagnostic: &Diagnostic) -> (usize, usize, String) {
    (
        diagnostic.primary.start,
        diagnostic.primary.end,
        diagnostic.message_key.clone(),
    )
}

fn byte_span(range: ByteRange) -> ByteSpan {
    ByteSpan {
        start: range.start,
        end: range.end,
    }
}
