use super::environment_parameters::{takes_environment, EnvironmentParameters};
use super::{
    error, type_ref_span, type_target, walk_module_types, walk_type, TypeAnnotationVisitor,
};
use crate::typed::{functions::TopLevelPureFunction, TypedResolution};
use crate::{ResolvedModule, SymbolKind, SymbolNamespace, TypedType};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, RelatedDiagnostic, TypeRecordField, TypeRef,
};
use std::collections::BTreeSet;

/// An environment is a record that names every service it needs, so it is
/// always known whether a service exists (spec 5.5). The operands of `R & S`
/// have a check of their own.
pub(super) fn collect(
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut check = EnvironmentCheck {
        resolved,
        resolution,
        parameters: EnvironmentParameters::collect(resolved),
        diagnostics,
    };
    walk_module_types(&resolved.declarations, &mut check);
}

struct EnvironmentCheck<'a, 'r> {
    resolved: &'a ResolvedModule,
    resolution: &'a TypedResolution<'r>,
    parameters: EnvironmentParameters,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl EnvironmentCheck<'_, '_> {
    fn report(&mut self, environment: &TypeRef) {
        report(
            environment,
            self.resolved,
            self.resolution,
            self.diagnostics,
        );
    }

    /// The type arguments of the declaration that is named at `name`.
    fn type_arguments(&mut self, name: ByteSpan, arguments: &[TypeRef]) {
        let Some(target) = self
            .resolved
            .references
            .iter()
            .find(|reference| {
                reference.origin == name
                    && matches!(
                        reference.namespace,
                        SymbolNamespace::Type | SymbolNamespace::Value
                    )
            })
            .and_then(|reference| reference.target)
        else {
            // The receiver decides which method a member names.
            if let Some(method) = self.resolution.instantiated_method(name) {
                let environments = self.parameters.of_method(self.resolved, &method);
                self.report_arguments(&environments, arguments);
            }
            return;
        };
        // With a wrong number, which has an error of its own, it is unknown
        // which parameter an argument is for.
        if self
            .resolution
            .callable(target)
            .is_some_and(|callable| callable.type_parameters.len() != arguments.len())
        {
            return;
        }
        let is_prelude = self
            .resolved
            .symbols
            .get(target.0 as usize)
            .is_some_and(|symbol| symbol.kind == SymbolKind::Prelude);
        let environments = match self.resolution.callable(target) {
            Some(callable) if is_prelude => standard_environments(callable),
            _ => self.parameters.of(self.resolved, target).clone(),
        };
        self.report_arguments(&environments, arguments);
    }

    fn report_arguments(&mut self, environments: &BTreeSet<usize>, arguments: &[TypeRef]) {
        for index in environments {
            if let Some(argument) = arguments.get(*index) {
                self.report(argument);
            }
        }
    }
}

impl TypeAnnotationVisitor for EnvironmentCheck<'_, '_> {
    fn visit_type(&mut self, type_ref: &TypeRef) {
        let TypeRef::Named {
            name,
            arguments,
            span,
        } = type_ref
        else {
            return;
        };
        let Some(first) = arguments.first() else {
            return;
        };
        let target = type_target(self.resolved, *span);
        let canonical = target
            .and_then(|target| self.resolved.symbols.get(target.0 as usize))
            .and_then(|symbol| symbol.canonical.as_deref());
        if canonical.is_some_and(takes_environment) || target.is_none() && name == "Effect" {
            self.report(first);
            return;
        }
        // A declaration such as `struct Job<R> { run: Effect<R, Never, Int> }`
        // takes environments as its own arguments. Expanding an alias also
        // finds the ones that an argument such as `F<_>` decides.
        let environments = target
            .map(|target| self.parameters.of(self.resolved, target).clone())
            .unwrap_or_default();
        for (index, argument) in arguments.iter().enumerate() {
            if environments.contains(&index)
                || is_environment_argument(type_ref, index, self.resolution)
            {
                self.report(argument);
            }
        }
    }

    fn visit_struct_type_arguments(&mut self, name: ByteSpan, arguments: &[TypeRef]) {
        self.type_arguments(name, arguments);
    }

    fn visit_value_type_arguments(&mut self, name: ByteSpan, arguments: &[TypeRef]) {
        self.type_arguments(name, arguments);
        for argument in arguments {
            walk_type(argument, self);
        }
    }
}

/// The type parameters that the signature of a Prelude function uses as an
/// environment.
fn standard_environments(callable: &TopLevelPureFunction) -> BTreeSet<usize> {
    fn scan(type_ref: &TypedType, found: &mut dyn FnMut(&str)) {
        match type_ref {
            TypedType::Named { name, arguments } => {
                if name == "Effect" {
                    if let Some(TypedType::Named { name, .. }) = arguments.first() {
                        found(name);
                    }
                }
                arguments.iter().for_each(|argument| scan(argument, found));
            }
            TypedType::Function { parameter, result } => {
                scan(parameter, found);
                scan(result, found);
            }
            _ => {}
        }
    }
    let mut environments = BTreeSet::new();
    let mut found = |name: &str| {
        environments.extend(
            callable
                .type_parameters
                .iter()
                .position(|parameter| parameter.name == name),
        );
    };
    for type_ref in callable.parameters.iter().chain([&callable.result]) {
        scan(type_ref, &mut found);
    }
    environments
}

/// No source can write this field name.
const MARKER: &str = "$environment";

/// Whether the alias that `type_ref` names uses its argument at `index` as an
/// environment, on its own or in `R & S`. The alias is expanded with a marked
/// record in place of the argument. A nominal type keeps the record as its own
/// argument, so only an alias can move it into an environment.
fn is_environment_argument(
    type_ref: &TypeRef,
    index: usize,
    resolution: &TypedResolution<'_>,
) -> bool {
    let mut marked = type_ref.clone();
    let TypeRef::Named {
        arguments, span, ..
    } = &mut marked
    else {
        return false;
    };
    arguments[index] = TypeRef::Record {
        closed: true,
        fields: vec![TypeRecordField {
            name: MARKER.to_owned(),
            name_span: *span,
            optional: false,
            type_ref: TypeRef::Hole { span: *span },
        }],
        span: *span,
    };
    has_marked_environment(&resolution.semantic_value_from_type_ref(&marked).type_ref)
}

fn has_marked_environment(type_ref: &TypedType) -> bool {
    let within = |types: &[TypedType]| types.iter().any(has_marked_environment);
    match type_ref {
        TypedType::Named { name, arguments } => {
            (name == "Effect" && arguments.first().is_some_and(is_marked)) || within(arguments)
        }
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            (takes_environment(canonical) && arguments.first().is_some_and(is_marked))
                || within(arguments)
        }
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| has_marked_environment(&field.type_ref)),
        TypedType::Tuple { elements } => within(elements),
        TypedType::Function { parameter, result } => {
            has_marked_environment(parameter) || has_marked_environment(result)
        }
        TypedType::RequirementMerge { operands } => within(operands),
        TypedType::TypeFunction { body, .. } => has_marked_environment(body),
        TypedType::Hole | TypedType::TypeFunctionParameter { .. } => false,
    }
}

fn is_marked(environment: &TypedType) -> bool {
    match environment {
        TypedType::Record { fields, .. } => fields.iter().any(|field| field.name == MARKER),
        TypedType::RequirementMerge { operands } => operands.iter().any(is_marked),
        _ => false,
    }
}

/// Whether the type parameter `name` is written in an argument of `type_ref`.
fn has_type_parameter(type_ref: &TypeRef, name: &str, resolved: &ResolvedModule) -> bool {
    let TypeRef::Named {
        name: written,
        arguments,
        span,
    } = type_ref
    else {
        return false;
    };
    let is_parameter = written == name
        && type_target(resolved, *span)
            .and_then(|target| resolved.symbols.get(target.0 as usize))
            .is_some_and(|symbol| symbol.kind == SymbolKind::TypeParameter);
    is_parameter
        || arguments
            .iter()
            .any(|argument| has_type_parameter(argument, name, resolved))
}

fn report(
    environment: &TypeRef,
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let optional = match environment {
        TypeRef::Hole { .. } | TypeRef::RequirementMerge { .. } => return,
        TypeRef::Record { fields, .. } => {
            let Some(field) = fields.iter().find(|field| field.optional) else {
                return;
            };
            Some((field.name.clone(), field.name_span))
        }
        TypeRef::Named { span, .. } => {
            let parameter = type_target(resolved, *span)
                .and_then(|target| resolved.symbols.get(target.0 as usize))
                .is_none_or(|symbol| symbol.kind == SymbolKind::TypeParameter);
            if parameter {
                return;
            }
            match resolution
                .semantic_value_from_type_ref(environment)
                .type_ref
            {
                TypedType::Record { fields, .. } => {
                    let Some(field) = fields.into_iter().find(|field| field.optional) else {
                        return;
                    };
                    Some((field.name, *span))
                }
                TypedType::Hole
                | TypedType::RequirementMerge { .. }
                | TypedType::TypeFunctionParameter { .. } => return,
                // An alias such as `alias Same<R> = R` stands for its argument.
                TypedType::Named { name, arguments }
                    if arguments.is_empty() && has_type_parameter(environment, &name, resolved) =>
                {
                    return;
                }
                _ => None,
            }
        }
        TypeRef::Tuple { .. } | TypeRef::Function { .. } => None,
    };
    let Some((name, span)) = optional else {
        diagnostics.push(error(
            "SES-E0001",
            "effect.environment-not-record",
            type_ref_span(environment),
        ));
        return;
    };
    let mut diagnostic = error("SES-E0001", "effect.environment-optional-field", span);
    diagnostic.related.push(RelatedDiagnostic {
        source: None,
        message: format!("`{name}` may be absent"),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
    });
    diagnostics.push(diagnostic);
}
