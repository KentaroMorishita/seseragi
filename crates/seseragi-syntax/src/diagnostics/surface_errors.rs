use super::{ByteRange, Diagnostic, DiagnosticFix, DiagnosticSeverity, RelatedDiagnostic};
use crate::{
    SurfaceBlockItem, SurfaceComprehensionClause, SurfaceConstraint, SurfaceDecl, SurfaceDoItem,
    SurfaceExpr, SurfaceImplMember, SurfaceMethod, SurfaceParameter, SurfacePattern,
    SurfaceRequirement, SurfaceTemplatePart, TypeRef,
};
use std::collections::BTreeSet;

pub(super) fn diagnostics(
    declarations: &[SurfaceDecl],
    existing: &[Diagnostic],
) -> Vec<Diagnostic> {
    let spans = collect(declarations);
    let mut seen = BTreeSet::new();
    spans
        .expressions
        .into_iter()
        .map(expected_expression)
        .chain(spans.patterns.into_iter().map(expected_pattern))
        .filter(|diagnostic| seen.insert((diagnostic.primary.start, diagnostic.primary.end)))
        .filter(|diagnostic| !covered_by_existing_error(diagnostic.primary, existing))
        .collect()
}

/// The types that the declarations write, in their signatures and bodies.
pub(crate) fn written_types(declarations: &[SurfaceDecl]) -> Vec<&TypeRef> {
    collect(declarations).types
}

#[derive(Default)]
struct Written<'a> {
    expressions: Vec<ByteRange>,
    patterns: Vec<ByteRange>,
    types: Vec<&'a TypeRef>,
}

impl<'a> Written<'a> {
    fn signature(
        &mut self,
        parameters: &'a [SurfaceParameter],
        return_type: Option<&'a TypeRef>,
        constraints: &'a [SurfaceConstraint],
    ) {
        self.types
            .extend(parameters.iter().map(|parameter| &parameter.type_ref));
        self.types.extend(return_type);
        self.constraints(constraints);
    }

    fn constraints(&mut self, constraints: &'a [SurfaceConstraint]) {
        self.types.extend(
            constraints
                .iter()
                .flat_map(|constraint| &constraint.arguments),
        );
    }

    fn effect(&mut self, requirements: &'a [SurfaceRequirement], failure: Option<&'a TypeRef>) {
        for requirement in requirements {
            match requirement {
                SurfaceRequirement::Shorthand { arguments, .. } => self.types.extend(arguments),
                SurfaceRequirement::Field { type_ref, .. } => self.types.push(type_ref),
            }
        }
        self.types.extend(failure);
    }

    fn method(&mut self, method: &'a SurfaceMethod) {
        self.signature(
            &method.parameters,
            Some(&method.return_type),
            &method.constraints,
        );
        self.body(method.body.as_ref());
    }

    fn body(&mut self, body: Option<&'a SurfaceExpr>) {
        if let Some(body) = body {
            collect_expression(body, self);
        }
    }
}

fn collect(declarations: &[SurfaceDecl]) -> Written<'_> {
    let mut written = Written::default();
    for declaration in declarations {
        match declaration {
            SurfaceDecl::Let {
                pattern,
                type_ref,
                body,
                ..
            } => {
                collect_pattern_errors(pattern, &mut written);
                written.types.extend(type_ref);
                written.body(body.as_ref());
            }
            SurfaceDecl::Fn {
                parameters,
                return_type,
                constraints,
                body,
                ..
            } => {
                written.signature(parameters, Some(return_type), constraints);
                written.body(body.as_ref());
            }
            SurfaceDecl::EffectFn {
                parameters,
                return_type,
                requirements,
                failure,
                constraints,
                body,
                ..
            } => {
                written.signature(parameters, return_type.as_ref(), constraints);
                written.effect(requirements, failure.as_ref());
                written.body(body.as_ref());
            }
            SurfaceDecl::Operator {
                parameters,
                return_type,
                constraints,
                body,
                ..
            } => {
                written.signature(parameters, Some(return_type), constraints);
                written.body(body.as_ref());
            }
            SurfaceDecl::Newtype { representation, .. } => written.types.push(representation),
            SurfaceDecl::Alias { target, .. } => written.types.push(target),
            SurfaceDecl::Type { variants, .. } => written.types.extend(
                variants
                    .iter()
                    .filter_map(|variant| variant.payload.as_ref()),
            ),
            SurfaceDecl::Struct { fields, .. } => written
                .types
                .extend(fields.iter().map(|field| &field.type_ref)),
            SurfaceDecl::Trait {
                constraints,
                methods,
                ..
            } => {
                written.constraints(constraints);
                for method in methods {
                    written.method(method);
                }
            }
            SurfaceDecl::Impl {
                target,
                constraints,
                members,
                ..
            } => {
                written.types.push(target);
                written.constraints(constraints);
                for member in members {
                    match member {
                        SurfaceImplMember::Method { method, .. } => written.method(method),
                        SurfaceImplMember::Operator {
                            parameters,
                            return_type,
                            body,
                            ..
                        } => {
                            written.signature(parameters, Some(return_type), &[]);
                            written.body(body.as_ref());
                        }
                    }
                }
            }
            SurfaceDecl::Instance {
                arguments,
                constraints,
                methods,
                ..
            } => {
                written.types.extend(arguments);
                written.constraints(constraints);
                for method in methods {
                    written.method(method);
                }
            }
        }
    }
    written
}

fn collect_pattern_errors(pattern: &SurfacePattern, written: &mut Written<'_>) {
    match pattern {
        SurfacePattern::Error { span } => written.patterns.push(ByteRange {
            start: span.start,
            end: span.end,
        }),
        SurfacePattern::Constructor { argument, .. } => {
            if let Some(argument) = argument {
                collect_pattern_errors(argument, written);
            }
        }
        SurfacePattern::Tuple { elements, .. } => {
            for element in elements {
                collect_pattern_errors(element, written);
            }
        }
        SurfacePattern::Array { elements, rest, .. }
        | SurfacePattern::List { elements, rest, .. } => {
            for element in elements {
                collect_pattern_errors(element, written);
            }
            if let Some(rest) = rest {
                collect_pattern_errors(rest, written);
            }
        }
        SurfacePattern::Record { fields, .. } | SurfacePattern::Struct { fields, .. } => {
            for field in fields {
                collect_pattern_errors(&field.pattern, written);
            }
        }
        SurfacePattern::Integer { .. }
        | SurfacePattern::String { .. }
        | SurfacePattern::Char { .. }
        | SurfacePattern::Boolean { .. }
        | SurfacePattern::Name { .. }
        | SurfacePattern::Unit { .. }
        | SurfacePattern::Wildcard { .. } => {}
    }
}

fn collect_expression<'a>(expression: &'a SurfaceExpr, written: &mut Written<'a>) {
    match expression {
        SurfaceExpr::Application {
            function, argument, ..
        }
        | SurfaceExpr::Index {
            receiver: function,
            index: argument,
            ..
        } => {
            collect_expression(function, written);
            collect_expression(argument, written);
        }
        SurfaceExpr::Prefix { operand, .. } => collect_expression(operand, written),
        SurfaceExpr::Assignment { target, value, .. } => {
            collect_expression(target, written);
            collect_expression(value, written);
        }
        SurfaceExpr::Member {
            receiver,
            type_arguments,
            ..
        } => {
            written.types.extend(type_arguments.iter().flatten());
            collect_expression(receiver, written);
        }
        SurfaceExpr::Tuple { elements, .. }
        | SurfaceExpr::Array { elements, .. }
        | SurfaceExpr::List { elements, .. } => {
            for element in elements {
                collect_expression(element, written);
            }
        }
        SurfaceExpr::Struct {
            type_arguments,
            items,
            ..
        } => {
            written.types.extend(type_arguments.iter().flatten());
            for item in items {
                collect_expression(item.value(), written);
            }
        }
        SurfaceExpr::Record { items, .. } => {
            for item in items {
                collect_expression(item.value(), written);
            }
        }
        SurfaceExpr::Template { parts, .. } => {
            for part in parts {
                if let SurfaceTemplatePart::Interpolation { value, .. } = part {
                    collect_expression(value, written);
                }
            }
        }
        SurfaceExpr::ArrayComprehension {
            element, clauses, ..
        }
        | SurfaceExpr::ListComprehension {
            element, clauses, ..
        } => {
            collect_expression(element, written);
            for clause in clauses {
                let expression = match clause {
                    SurfaceComprehensionClause::Generator {
                        pattern, source, ..
                    } => {
                        collect_pattern_errors(pattern, written);
                        source
                    }
                    SurfaceComprehensionClause::Guard { condition, .. } => condition,
                };
                collect_expression(expression, written);
            }
        }
        SurfaceExpr::Binary { left, right, .. } => {
            collect_expression(left, written);
            collect_expression(right, written);
        }
        SurfaceExpr::InfixChain { first, steps, .. } => {
            collect_expression(first, written);
            for step in steps {
                collect_expression(&step.operand, written);
            }
        }
        SurfaceExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expression(condition, written);
            collect_expression(then_branch, written);
            collect_expression(else_branch, written);
        }
        SurfaceExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_expression(scrutinee, written);
            for arm in arms {
                collect_pattern_errors(&arm.pattern, written);
                if let Some(guard) = &arm.guard {
                    collect_expression(guard, written);
                }
                collect_expression(&arm.body, written);
            }
        }
        SurfaceExpr::Block { items, result, .. } => {
            for item in items {
                let value = match item {
                    SurfaceBlockItem::Let {
                        pattern,
                        type_ref,
                        value,
                        ..
                    } => {
                        collect_pattern_errors(pattern, written);
                        written.types.extend(type_ref);
                        value
                    }
                    SurfaceBlockItem::Function {
                        parameters,
                        effect,
                        return_type,
                        constraints,
                        value,
                        ..
                    } => {
                        written.signature(parameters, Some(return_type), constraints);
                        if let Some(effect) = effect {
                            written.effect(&effect.requirements, effect.failure.as_ref());
                        }
                        value
                    }
                };
                collect_expression(value, written);
            }
            collect_expression(result, written);
        }
        SurfaceExpr::Do { items, result, .. } => {
            for item in items {
                let value = match item {
                    SurfaceDoItem::Bind { pattern, value, .. } => {
                        collect_pattern_errors(pattern, written);
                        value
                    }
                    SurfaceDoItem::Let {
                        pattern,
                        type_ref,
                        value,
                        ..
                    } => {
                        collect_pattern_errors(pattern, written);
                        written.types.extend(type_ref);
                        value
                    }
                    SurfaceDoItem::Expression { value, .. } => value,
                };
                collect_expression(value, written);
            }
            if let Some(result) = result {
                collect_expression(result, written);
            }
        }
        SurfaceExpr::Grouped { value, .. } => collect_expression(value, written),
        SurfaceExpr::Lambda {
            parameter, body, ..
        } => {
            written.types.extend(&parameter.type_ref);
            collect_expression(body, written);
        }
        SurfaceExpr::EffectfulFor {
            pattern,
            source,
            body,
            ..
        } => {
            collect_pattern_errors(pattern, written);
            collect_expression(source, written);
            collect_expression(body, written);
        }
        SurfaceExpr::Error { span } => written.expressions.push(ByteRange {
            start: span.start,
            end: span.end,
        }),
        SurfaceExpr::Unit { .. }
        | SurfaceExpr::Integer { .. }
        | SurfaceExpr::Float { .. }
        | SurfaceExpr::String { .. }
        | SurfaceExpr::Char { .. }
        | SurfaceExpr::Boolean { .. } => {}
        SurfaceExpr::Name { type_arguments, .. } => {
            written.types.extend(type_arguments.iter().flatten());
        }
    }
}

fn covered_by_existing_error(range: ByteRange, existing: &[Diagnostic]) -> bool {
    existing.iter().any(|diagnostic| {
        diagnostic.severity == DiagnosticSeverity::Error
            && ((diagnostic.primary.start <= range.start && diagnostic.primary.end >= range.end)
                || (diagnostic.primary.start >= range.start && diagnostic.primary.end <= range.end))
    })
}

fn expected_expression(primary: ByteRange) -> Diagnostic {
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-P0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "parser.expected-expression".to_owned(),
        primary,
        related: Vec::<RelatedDiagnostic>::new(),
        fixes: Vec::<DiagnosticFix>::new(),
    }
}

fn expected_pattern(primary: ByteRange) -> Diagnostic {
    let mut diagnostic = expected_expression(primary);
    diagnostic.message_key = "parser.expected-pattern".to_owned();
    diagnostic
}
