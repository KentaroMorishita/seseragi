use super::{ByteRange, Diagnostic, DiagnosticFix, DiagnosticSeverity, RelatedDiagnostic};
use crate::surface::is_reserved;
use crate::{
    ByteSpan, SurfaceBlockItem, SurfaceComprehensionClause, SurfaceConstraint, SurfaceDecl,
    SurfaceDoItem, SurfaceExpr, SurfaceForeignMember, SurfaceForeignModule, SurfaceImplMember,
    SurfaceMethod, SurfaceParameter, SurfacePattern, SurfaceRecordItem, SurfaceRequirement,
    SurfaceTemplatePart, TypeRef,
};
use std::collections::BTreeSet;

pub(super) fn diagnostics(
    declarations: &[SurfaceDecl],
    foreign_modules: &[SurfaceForeignModule],
    existing: &[Diagnostic],
) -> Vec<Diagnostic> {
    let mut spans = collect(declarations);
    for module in foreign_modules {
        spans.foreign_members(&module.members);
    }
    let reserved = spans.reserved_names();
    let mut seen = BTreeSet::new();
    spans
        .expressions
        .into_iter()
        .map(expected_expression)
        .chain(spans.patterns.into_iter().map(expected_pattern))
        .chain(reserved.into_iter().map(reserved_name))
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
    /// The reserved words written as the name of a value, method or field.
    reserved: Vec<ByteRange>,
}

impl<'a> Written<'a> {
    fn name(&mut self, name: &str, span: ByteSpan) {
        if is_reserved(name) {
            self.reserved.push(ByteRange {
                start: span.start,
                end: span.end,
            });
        }
    }

    /// The reserved words in the names, with those of the fields of record
    /// types.
    fn reserved_names(&mut self) -> Vec<ByteRange> {
        let mut types = self.types.clone();
        while let Some(type_ref) = types.pop() {
            match type_ref {
                TypeRef::Named { arguments, .. } => types.extend(arguments),
                TypeRef::Record { fields, .. } => {
                    for field in fields {
                        self.name(&field.name, field.name_span);
                        types.push(&field.type_ref);
                    }
                }
                TypeRef::Tuple { elements, .. } => types.extend(elements),
                TypeRef::Function {
                    parameter, result, ..
                } => types.extend([parameter.as_ref(), result.as_ref()]),
                TypeRef::RequirementMerge { operands, .. } => types.extend(operands),
                TypeRef::Hole { .. } => {}
            }
        }
        std::mem::take(&mut self.reserved)
    }

    fn foreign_members(&mut self, members: &'a [SurfaceForeignMember]) {
        for member in members {
            match member {
                SurfaceForeignMember::Function {
                    name,
                    name_span,
                    parameters,
                    return_type,
                    ..
                } => {
                    self.name(name, *name_span);
                    self.signature(parameters, Some(return_type), &[]);
                }
                SurfaceForeignMember::Value {
                    name,
                    name_span,
                    type_ref,
                    ..
                } => {
                    self.name(name, *name_span);
                    self.types.push(type_ref);
                }
                SurfaceForeignMember::Namespace {
                    name,
                    name_span,
                    members,
                    ..
                } => {
                    self.name(name, *name_span);
                    self.foreign_members(members);
                }
                SurfaceForeignMember::OpaqueType { .. } => {}
            }
        }
    }

    fn signature(
        &mut self,
        parameters: &'a [SurfaceParameter],
        return_type: Option<&'a TypeRef>,
        constraints: &'a [SurfaceConstraint],
    ) {
        for parameter in parameters {
            self.name(&parameter.name, parameter.name_span);
            self.types.push(&parameter.type_ref);
        }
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
                SurfaceRequirement::Field {
                    name,
                    name_span,
                    type_ref,
                    ..
                } => {
                    self.name(name, *name_span);
                    self.types.push(type_ref);
                }
            }
        }
        self.types.extend(failure);
    }

    fn method(&mut self, method: &'a SurfaceMethod) {
        self.name(&method.name, method.name_span);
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
            SurfaceDecl::Struct { fields, .. } => {
                for field in fields {
                    written.name(&field.name, field.name_span);
                    written.types.push(&field.type_ref);
                }
            }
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
        SurfacePattern::Name {
            name, name_span, ..
        } => written.name(name, *name_span),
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
                written.name(&field.name, field.name_span);
                collect_pattern_errors(&field.pattern, written);
            }
        }
        SurfacePattern::Integer { .. }
        | SurfacePattern::String { .. }
        | SurfacePattern::Char { .. }
        | SurfacePattern::Boolean { .. }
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
            field,
            field_span,
            type_arguments,
            ..
        } => {
            written.name(field, *field_span);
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
                if let SurfaceRecordItem::Field {
                    name, name_span, ..
                } = item
                {
                    written.name(name, *name_span);
                }
                collect_expression(item.value(), written);
            }
        }
        SurfaceExpr::Record { items, .. } => {
            for item in items {
                if let SurfaceRecordItem::Field {
                    name, name_span, ..
                } = item
                {
                    written.name(name, *name_span);
                }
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
                        name,
                        name_span,
                        parameters,
                        effect,
                        return_type,
                        constraints,
                        value,
                        ..
                    } => {
                        written.name(name, *name_span);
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
            written.name(&parameter.name, parameter.name_span);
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
        SurfaceExpr::Name {
            name,
            type_arguments,
            span,
        } => {
            written.name(name, *span);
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

fn reserved_name(primary: ByteRange) -> Diagnostic {
    let mut diagnostic = expected_expression(primary);
    diagnostic.message_key = "parser.reserved-name".to_owned();
    diagnostic
}
