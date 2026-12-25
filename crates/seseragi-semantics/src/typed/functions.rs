use crate::{TypedConstraint, TypedType};
use seseragi_syntax::{SurfaceParameter, TypeParameter};

use super::semantic_types::SemanticTypeKey;
use super::TypedResolution;

mod generic;
mod widening;

pub(crate) use generic::{
    evidence_type, infer_type_parameters, instantiated_application,
    instantiated_application_indexed, instantiated_application_result_type, is_effect_or_stream,
    result_widening_minimums, split_constructor_application, substitute_type_parameters,
    InstantiatedApplication,
};
pub(crate) use widening::{
    reopen_annotated_parameters, reopen_widened_channels, widens_into, widens_services,
    ReopenedServices,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TopLevelPureFunction {
    pub(crate) symbol: String,
    pub(crate) trait_identity: Option<String>,
    pub(crate) trait_method: Option<String>,
    pub(crate) type_parameters: Vec<TypeParameter>,
    pub(crate) constraints: Vec<TypedConstraint>,
    pub(crate) constraint_identities: Vec<Option<String>>,
    pub(crate) parameters: Vec<TypedType>,
    pub(crate) semantic_parameters: Vec<SemanticTypeKey>,
    pub(crate) result: TypedType,
    pub(crate) semantic_result: SemanticTypeKey,
}

pub(crate) fn typed_parameters_from_surface(
    parameters: &[SurfaceParameter],
    resolution: &TypedResolution<'_>,
) -> Vec<crate::TypedParameter> {
    if parameters.is_empty() {
        return vec![crate::TypedParameter::ImplicitUnit {
            type_ref: super::resolution::canonical_unit_value_type().type_ref,
        }];
    }
    parameters
        .iter()
        .map(|parameter| crate::TypedParameter::Named {
            name: parameter.name.clone(),
            type_ref: resolution
                .semantic_value_from_type_ref(&parameter.type_ref)
                .type_ref,
            origin: parameter.name_span,
        })
        .collect()
}

pub(super) fn application_result_type_from(
    parameters: &[TypedType],
    result: TypedType,
    argument_count: usize,
) -> TypedType {
    parameters[argument_count..]
        .iter()
        .rev()
        .fold(result, |result, parameter| TypedType::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(result),
        })
}
