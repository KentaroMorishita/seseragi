//! What `lint --explain` says about the use of a generic name (spec 12.14).
//! Each function runs only for a mismatch that is already found, and stays out
//! of the frames of the recursive checker.

use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceRecordItem, TypeParameter};

use super::let_inference::mentions_named_variable;
use super::{PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::explained::{ExplainedTypes, FixingValue, Instantiation};
use crate::typed::functions::{InstantiatedApplication, TopLevelPureFunction};
use crate::typed::pure_issues::{
    ArrayIssue, ConflictSource, ExpectedBy, PureCallIssue, RecordIssue, SavedConflict,
};
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticStruct, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::inferred_type_from_expr;
use crate::{ResolvedSymbol, SymbolId, SymbolKind, TypedType};

/// A call of a generic function whose arguments are typed.
pub(super) struct GenericCall<'a> {
    pub(super) callee: ByteSpan,
    /// Before the type arguments that the call writes replace its parameters.
    pub(super) signature: &'a TopLevelPureFunction,
    pub(super) application: &'a InstantiatedApplication,
    /// The type parameters that the call left open.
    pub(super) open: &'a [TypeParameter],
    pub(super) arguments: &'a [&'a SurfaceExpr],
    pub(super) argument_types: &'a [SemanticValueType],
    /// Whether the call writes its type arguments.
    pub(super) explicit: bool,
}

impl GenericCall<'_> {
    /// Explains the mismatch that `issue` has with a parameter of this call.
    #[inline(never)]
    pub(super) fn explain(
        &self,
        issue: &mut Option<PureCallIssue>,
        context: &PureExpressionContext<'_>,
    ) {
        match issue {
            Some(PureCallIssue::ArgumentType {
                index,
                expected_by: ExpectedBy::Callee(callee),
                explained,
                ..
            }) if *callee == self.callee => self.record(*index, explained, context),
            Some(
                PureCallIssue::LambdaBodyTypeMismatch {
                    expected_by: Some(by),
                    explained,
                    ..
                }
                | PureCallIssue::LambdaParameterTypeMismatch {
                    expected_by: Some(by),
                    explained,
                    ..
                },
            ) => {
                if let Some(index) = by.parameter_of(self.callee) {
                    self.record(*index, explained, context);
                }
            }
            _ => {}
        }
    }

    /// Explains a mismatch inside the argument at `index`, whose expected type
    /// comes from the parameter of this call.
    #[inline(never)]
    pub(super) fn explain_argument(
        &self,
        index: usize,
        argument: &mut SurfaceExpressionAnalysis,
        context: &PureExpressionContext<'_>,
    ) {
        self.explain(&mut argument.pure_call_issue, context);
        if let Some(ArrayIssue::ElementTypeMismatch {
            conflict: Some(conflict),
            ..
        }) = &mut argument.array_issue
        {
            if conflict
                .expected
                .as_mut()
                .is_some_and(|by| by.parameter_of(self.callee).is_some())
            {
                self.record(index, &mut conflict.explained, context);
            }
        }
    }

    fn record(
        &self,
        index: usize,
        explained: &mut ExplainedTypes,
        context: &PureExpressionContext<'_>,
    ) {
        if explained.instantiation().is_some() {
            return;
        }
        let parameters = &self.signature.parameters;
        let Some(declared) = parameters.get(index) else {
            return;
        };
        let shared = mentioned(declared, &self.signature.type_parameters);
        let Some(symbol) = context
            .target(self.callee)
            .or_else(|| context.operator_target(self.callee))
            .and_then(|target| context.resolution.symbol(target))
        else {
            return;
        };
        if shared.is_empty() {
            return;
        }
        let scheme = scheme_of(self.signature);
        let instance = function(
            self.application.parameters.iter().cloned(),
            self.application.result.clone(),
        );
        let mut instantiation = Instantiation::new(
            symbol.spelling.clone(),
            self.callee,
            &scheme,
            &instance,
            self.open,
        );
        instantiation.declaration = generalized_at(symbol);
        if !self.explicit {
            instantiation.fixed_by = self
                .arguments
                .iter()
                .zip(self.argument_types)
                .enumerate()
                .filter(|(other, (_, actual))| {
                    *other != index
                        && parameters
                            .get(*other)
                            .is_some_and(|other| !mentioned(other, &shared).is_empty())
                        && self
                            .application
                            .parameters
                            .get(*other)
                            .is_some_and(|expected| {
                                semantic_values_are_compatible(expected, actual)
                            })
                })
                .map(|(other, (argument, actual))| {
                    FixingValue::new(Some(other), argument.span(), actual)
                })
                .take(1)
                .collect();
        }
        *explained.instantiation_mut() = Some(instantiation);
    }
}

/// Explains the mismatch of a field of a generic struct.
#[inline(never)]
pub(super) fn explain_struct_field(
    issue: &mut Option<RecordIssue>,
    (owner, struct_type): (SymbolId, &SemanticStruct),
    arguments: &[SemanticValueType],
    explicit: bool,
    (items, values): (&[SurfaceRecordItem], &[SurfaceExpressionAnalysis]),
    context: &PureExpressionContext<'_>,
) {
    let Some(RecordIssue::StructFieldType {
        field,
        name,
        conflict: Some(conflict),
        ..
    }) = issue
    else {
        return;
    };
    let SavedConflict {
        expected: Some(ConflictSource::Rule(_, origin)),
        explained,
        ..
    } = conflict.as_mut()
    else {
        return;
    };
    let declared = |name: &str| {
        struct_type
            .fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| &field.type_ref.type_ref)
    };
    let parameters = struct_type
        .type_parameter_names
        .iter()
        .map(TypeParameter::value)
        .collect::<Vec<_>>();
    let shared = declared(name).map_or_else(Vec::new, |field| mentioned(field, &parameters));
    if shared.is_empty() {
        return;
    }
    let struct_value = |arguments: Vec<SemanticValueType>| SemanticValueType {
        type_ref: context.resolution.nominal_type_ref(
            owner,
            &struct_type.name,
            arguments
                .iter()
                .map(|argument| argument.type_ref.clone())
                .collect(),
        ),
        key: SemanticTypeKey::Struct { owner, arguments },
    };
    let scheme = struct_value(
        struct_type
            .type_parameters
            .iter()
            .zip(&struct_type.type_parameter_names)
            .map(|(parameter, name)| SemanticValueType {
                type_ref: TypedType::Named {
                    name: name.clone(),
                    arguments: Vec::new(),
                },
                key: SemanticTypeKey::TypeParameter(*parameter),
            })
            .collect(),
    );
    let mut instantiation = Instantiation::new(
        struct_type.name.clone(),
        *origin,
        &scheme,
        &struct_value(arguments.to_vec()),
        &[],
    );
    if !explicit {
        let fields = context
            .semantic_types()
            .instantiate_struct_fields(owner, arguments)
            .unwrap_or_default();
        instantiation.fixed_by = items
            .iter()
            .zip(values)
            .filter_map(|(item, analysis)| {
                let SurfaceRecordItem::Field { name, value, .. } = item else {
                    return None;
                };
                let actual = SemanticValueType {
                    type_ref: inferred_type_from_expr(&analysis.value),
                    key: analysis.semantic_type.clone(),
                };
                let fits = value.span() != *field
                    && declared(name).is_some_and(|field| !mentioned(field, &shared).is_empty())
                    && fields.iter().any(|field| {
                        field.name == *name
                            && semantic_values_are_compatible(&field.type_ref, &actual)
                    });
                fits.then(|| FixingValue::new(None, value.span(), &actual))
            })
            .take(1)
            .collect();
    }
    *explained.instantiation_mut() = Some(instantiation);
}

/// Explains the type of a mismatched `value` that is the name of a generic
/// function or `let`.
#[inline(never)]
pub(crate) fn explain_value(
    explained: &mut ExplainedTypes,
    value: &SurfaceExpr,
    actual: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) {
    let mut value = value;
    while let SurfaceExpr::Grouped { value: inner, .. } = value {
        value = inner;
    }
    let SurfaceExpr::Name { span, .. } = value else {
        return;
    };
    let Some(target) = context.target(*span) else {
        return;
    };
    let (Some(symbol), Some(signature)) = (
        context.resolution.symbol(target),
        context.callable_value(target),
    ) else {
        return;
    };
    let scheme = scheme_of(&signature);
    // A value such as `Nothing` whose type the use leaves open is not worth a
    // step.
    if signature.type_parameters.is_empty() || scheme.type_ref == actual.type_ref {
        return;
    }
    let mut instantiation =
        Instantiation::of_value(symbol.spelling.clone(), *span, &scheme, actual);
    instantiation.declaration = generalized_at(symbol);
    explained.set_value(instantiation);
}

/// Where this module generalizes the type of `symbol`. A local `let` is a
/// pattern binding.
fn generalized_at(symbol: &ResolvedSymbol) -> Option<ByteSpan> {
    matches!(
        symbol.kind,
        SymbolKind::Let
            | SymbolKind::Function
            | SymbolKind::EffectFunction
            | SymbolKind::PatternBinding
    )
    .then_some(symbol.origin)
}

fn scheme_of(signature: &TopLevelPureFunction) -> SemanticValueType {
    function(
        signature
            .parameters
            .iter()
            .zip(&signature.semantic_parameters)
            .map(|(type_ref, key)| SemanticValueType {
                type_ref: type_ref.clone(),
                key: key.clone(),
            }),
        SemanticValueType {
            type_ref: signature.result.clone(),
            key: signature.semantic_result.clone(),
        },
    )
}

/// The ones of `parameters` that occur in `type_ref`.
fn mentioned(type_ref: &TypedType, parameters: &[TypeParameter]) -> Vec<TypeParameter> {
    parameters
        .iter()
        .filter(|parameter| mentions_named_variable(type_ref, &parameter.name))
        .cloned()
        .collect()
}

fn function(
    parameters: impl DoubleEndedIterator<Item = SemanticValueType>,
    result: SemanticValueType,
) -> SemanticValueType {
    parameters.rev().fold(result, |result, parameter| {
        SemanticValueType::function(parameter, result)
    })
}
