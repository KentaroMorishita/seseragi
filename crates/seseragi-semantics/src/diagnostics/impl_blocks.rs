use std::collections::BTreeMap;

use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticEdit, DiagnosticFix, DiagnosticSeverity,
    RelatedDiagnostic, SurfaceDecl, SurfaceImplMember, TypeRef,
};

use crate::{ResolvedModule, SymbolId, SymbolNamespace};

use super::TypedResolution;

pub(super) fn collect_impl_diagnostics(
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut methods = BTreeMap::<(SymbolId, String), ByteSpan>::new();

    for declaration in &resolved.declarations {
        let SurfaceDecl::Impl {
            type_parameters,
            target,
            members,
            span,
            ..
        } = declaration
        else {
            continue;
        };
        if let Some(unused) = type_parameters
            .iter()
            .find(|parameter| !type_ref_mentions(target, &parameter.name))
        {
            diagnostics.push(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: "SES-T0503".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "impl.unused-type-parameter".to_owned(),
                primary: byte_range(type_ref_span(target)),
                related: vec![RelatedDiagnostic {
                    source: None,
                    message: format!(
                        "impl type parameter {} does not appear in the impl target",
                        unused.name
                    ),
                    primary: byte_range(*span),
                }],
                fixes: Vec::new(),
            });
            continue;
        }
        let Some(owner) = resolution.local_nominal_owner(target) else {
            if names_trait(resolved, target) {
                diagnostics.push(trait_instance_with_impl(*span, target));
                continue;
            }
            diagnostics.push(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: "SES-T0503".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "impl.target-not-local-nominal".to_owned(),
                primary: byte_range(type_ref_span(target)),
                related: vec![RelatedDiagnostic {
                    source: None,
                    message: "inherent impl target must be a nominal type defined in this module"
                        .to_owned(),
                    primary: byte_range(*span),
                }],
                fixes: Vec::new(),
            });
            continue;
        };
        // A type with the wrong number of type arguments, or a `_`, already
        // fails with `SES-T0601`, `SES-T0604` or `SES-T0606`, so no type is
        // compared with it.
        let comparable = |type_ref: &TypeRef| !resolution.arity_mismatches().within(type_ref);
        let target_comparable = comparable(target);

        for member in members {
            let method = match member {
                SurfaceImplMember::Method { method, .. } => method,
                SurfaceImplMember::Operator {
                    spelling,
                    spelling_span,
                    parameters,
                    return_type,
                    span,
                    ..
                } => {
                    let Some(operator) = seseragi_syntax::declarable_standard_operator(spelling)
                    else {
                        diagnostics.push(Diagnostic {
                            type_difference: None,
                            inference_conflict: None,
                            id: String::new(),
                            code: "SES-T0504".to_owned(),
                            severity: DiagnosticSeverity::Error,
                            message_key: "impl.operator-not-overloadable".to_owned(),
                            primary: byte_range(*spelling_span),
                            related: vec![RelatedDiagnostic {
                                source: None,
                                message: format!(
                                    "operator {spelling} cannot declare an individual overload"
                                ),
                                primary: byte_range(*span),
                            }],
                            fixes: Vec::new(),
                        });
                        continue;
                    };
                    if parameters.len() != 1 {
                        diagnostics.push(invalid_operator_signature(
                            *spelling_span,
                            *span,
                            "binary operator overload must declare exactly one right operand",
                        ));
                        continue;
                    }
                    if operator.kind == seseragi_syntax::StandardOperatorKind::Equality
                        && target_comparable
                        && comparable(&parameters[0].type_ref)
                        && !resolution.same_semantic_type(&parameters[0].type_ref, target)
                    {
                        diagnostics.push(invalid_operator_signature(
                            type_ref_span(&parameters[0].type_ref),
                            *span,
                            "equality operator right operand must match the impl target",
                        ));
                        continue;
                    }
                    if operator.kind == seseragi_syntax::StandardOperatorKind::Equality
                        && comparable(return_type)
                        && !resolution.type_has_canonical_identity(return_type, "std/prelude::Bool")
                    {
                        diagnostics.push(invalid_operator_signature(
                            type_ref_span(return_type),
                            *span,
                            "equality operator must return Bool",
                        ));
                    }
                    continue;
                }
            };
            let Some(self_parameter) = method.parameters.first() else {
                diagnostics.push(invalid_self_diagnostic(
                    method.name_span,
                    method.span,
                    "inherent method must declare self as its first parameter",
                ));
                continue;
            };
            if self_parameter.name != "self" {
                diagnostics.push(invalid_self_diagnostic(
                    self_parameter.name_span,
                    method.span,
                    "inherent method first parameter must be named self",
                ));
                continue;
            }
            if target_comparable
                && comparable(&self_parameter.type_ref)
                && !resolution.same_semantic_type(&self_parameter.type_ref, target)
            {
                diagnostics.push(invalid_self_diagnostic(
                    type_ref_span(&self_parameter.type_ref),
                    method.span,
                    "inherent method self type must match the impl target",
                ));
                continue;
            }

            let key = (owner, method.name.clone());
            if let Some(first) = methods.get(&key) {
                diagnostics.push(Diagnostic {
                    type_difference: None,
                    inference_conflict: None,
                    id: String::new(),
                    code: "SES-N0002".to_owned(),
                    severity: DiagnosticSeverity::Error,
                    message_key: "name.duplicate-definition".to_owned(),
                    primary: byte_range(method.name_span),
                    related: vec![RelatedDiagnostic {
                        source: None,
                        message: format!("inherent method {} was first defined here", method.name),
                        primary: byte_range(*first),
                    }],
                    fixes: Vec::new(),
                });
            } else {
                methods.insert(key, method.name_span);
            }
        }
    }
}

/// Whether `name` occurs as a type in `type_ref`. An impl parameter must be
/// fixed by the receiver type, so it has to appear in the target.
fn type_ref_mentions(type_ref: &TypeRef, name: &str) -> bool {
    match type_ref {
        TypeRef::Named {
            name: spelling,
            arguments,
            ..
        } => {
            spelling == name
                || arguments
                    .iter()
                    .any(|argument| type_ref_mentions(argument, name))
        }
        TypeRef::Record { fields, .. } => fields
            .iter()
            .any(|field| type_ref_mentions(&field.type_ref, name)),
        TypeRef::Tuple { elements, .. } => elements
            .iter()
            .any(|element| type_ref_mentions(element, name)),
        TypeRef::Function {
            parameter, result, ..
        } => type_ref_mentions(parameter, name) || type_ref_mentions(result, name),
        TypeRef::RequirementMerge { operands, .. } => operands
            .iter()
            .any(|operand| type_ref_mentions(operand, name)),
        TypeRef::Hole { .. } => false,
    }
}

/// `impl Show<User>` names a trait where an inherent `impl` needs a type.
fn names_trait(resolved: &ResolvedModule, target: &TypeRef) -> bool {
    let TypeRef::Named { name, .. } = target else {
        return false;
    };
    resolved
        .symbols
        .iter()
        .any(|symbol| symbol.namespace == SymbolNamespace::Trait && symbol.spelling == *name)
        || crate::prelude::is_standalone_symbol(SymbolNamespace::Trait, name)
}

/// A trait instance is declared with `instance` (spec 3.12, `SES-T0502`).
/// The related note covers the trait name, so it is not reported again as an
/// unresolved type.
fn trait_instance_with_impl(declaration: ByteSpan, target: &TypeRef) -> Diagnostic {
    let TypeRef::Named { name, .. } = target else {
        unreachable!("names_trait accepts only a named target")
    };
    let keyword = ByteRange {
        start: declaration.start,
        end: declaration.start + "impl".len(),
    };
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-T0502".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "impl.trait-instance".to_owned(),
        primary: keyword.clone(),
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!("{name} is a trait"),
            primary: byte_range(type_ref_span(target)),
        }],
        fixes: vec![DiagnosticFix {
            title: "Replace with `instance`".to_owned(),
            edits: vec![DiagnosticEdit {
                range: keyword,
                replacement: "instance".to_owned(),
            }],
        }],
    }
}

fn invalid_self_diagnostic(primary: ByteSpan, declaration: ByteSpan, message: &str) -> Diagnostic {
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-T0503".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "impl.invalid-self-parameter".to_owned(),
        primary: byte_range(primary),
        related: vec![RelatedDiagnostic {
            source: None,
            message: message.to_owned(),
            primary: byte_range(declaration),
        }],
        fixes: Vec::new(),
    }
}

fn invalid_operator_signature(
    primary: ByteSpan,
    declaration: ByteSpan,
    message: &str,
) -> Diagnostic {
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-T0505".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "impl.invalid-operator-signature".to_owned(),
        primary: byte_range(primary),
        related: vec![RelatedDiagnostic {
            source: None,
            message: message.to_owned(),
            primary: byte_range(declaration),
        }],
        fixes: Vec::new(),
    }
}

fn type_ref_span(type_ref: &TypeRef) -> ByteSpan {
    match type_ref {
        TypeRef::Named { span, .. }
        | TypeRef::Hole { span }
        | TypeRef::Record { span, .. }
        | TypeRef::Tuple { span, .. }
        | TypeRef::Function { span, .. }
        | TypeRef::RequirementMerge { span, .. } => *span,
    }
}

fn byte_range(span: ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}

#[cfg(test)]
mod tests {
    use super::super::semantic_diagnostics;

    #[test]
    fn rejects_an_impl_for_a_non_local_nominal_type() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-impl-target/main.ssrg",
            "impl Int { fn value self: Int -> Int = self }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0503");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "impl.target-not-local-nominal"
        );
    }

    #[test]
    fn rejects_an_inherent_method_without_a_self_parameter() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-impl-self/main.ssrg",
            "struct Box { value: Int }\nimpl Box { fn value unit: Unit -> Int = 1 }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0503");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "impl.invalid-self-parameter"
        );
    }

    #[test]
    fn rejects_duplicate_inherent_methods_across_impl_blocks() {
        let diagnostics = semantic_diagnostics(
            "artifact/duplicate-inherent-method/main.ssrg",
            "struct Box { value: Int }\nimpl Box { fn get self: Box -> Int = self.value }\nimpl Box { fn get self: Box -> Int = self.value }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0002");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "name.duplicate-definition"
        );
    }

    #[test]
    fn rejects_an_operator_that_is_not_individually_overloadable() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-impl-operator/main.ssrg",
            "struct Box { value: Int }\nimpl Box { operator != self -> other: Box -> Bool = False }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0504");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "impl.operator-not-overloadable"
        );
    }

    #[test]
    fn rejects_an_operator_sugar_that_duplicates_an_explicit_instance() {
        let diagnostics = semantic_diagnostics(
            "artifact/duplicate-impl-operator/main.ssrg",
            "struct Score { value: Int }\n\
             instance Add<Score, Int, Score> {\n\
               fn add left: Score -> right: Int -> Score = left\n\
             }\n\
             impl Score {\n\
               operator + self -> right: Int -> Score = self\n\
             }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0202");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "trait.instance-duplicate"
        );
    }

    #[test]
    fn rejects_an_equality_operator_with_the_wrong_signature() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-equality-operator/main.ssrg",
            "struct Score { value: Int }\nimpl Score { operator == self -> other: Int -> Int = 0 }\n",
        );

        assert_eq!(
            diagnostics
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message_key.as_str())
                .collect::<Vec<_>>(),
            [
                "trait.instance-method-signature-mismatch",
                "impl.invalid-operator-signature"
            ],
            "{diagnostics:#?}"
        );
    }
}
