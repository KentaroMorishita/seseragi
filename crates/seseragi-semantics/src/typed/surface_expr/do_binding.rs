//! The type of a value that a do block binds.
//!
//! The value is typed on its own first. `succeed Nothing` then leaves a part
//! of its type open, and `queue.unbounded ()` has no type at all. The
//! statements that use the bound names decide that part, and the value is
//! typed again at the type they give. A `do` in an `effect fn` and one in any
//! other expression follow the same steps.

use super::let_inference::{infer_do_bindings, InferredBindings};
use super::open_branch;
use super::{PureExpressionContext, SemanticTypeKey, SurfaceExpressionAnalysis};
use crate::typed::semantic_types::SemanticValueType;
use crate::typed::type_ref::{application_argument_type_from_expr, typed_type_contains_hole};
use crate::TypedType;
use seseragi_syntax::{SurfaceDoItem, SurfaceExpr};
use std::cell::OnceCell;

/// The binds of one do block. `context` is the context around the block.
pub(crate) struct DoBindings<'e, 'c, 'r> {
    items: &'e [SurfaceDoItem],
    result: Option<&'e SurfaceExpr>,
    context: &'c PureExpressionContext<'r>,
    from_statements: OnceCell<InferredBindings>,
    from_contract: OnceCell<InferredBindings>,
}

/// A typed value, and the type that the pattern of its bind receives. `None`
/// leaves the type to the analysis.
pub(crate) struct BoundValue<I> {
    pub(crate) analysis: SurfaceExpressionAnalysis,
    pub(crate) issues: I,
    pub(crate) payload: Option<SemanticValueType>,
}

impl<'e, 'c, 'r> DoBindings<'e, 'c, 'r> {
    pub(crate) fn new(
        items: &'e [SurfaceDoItem],
        result: Option<&'e SurfaceExpr>,
        context: &'c PureExpressionContext<'r>,
    ) -> Self {
        Self {
            items,
            result,
            context,
            from_statements: OnceCell::new(),
            from_contract: OnceCell::new(),
        }
    }

    /// Types the value of the bind at `index`. `own` is the value typed
    /// without the rest of the block, `type_value` types it again at an
    /// expected type, and `failed` tells whether an analysis has errors.
    pub(crate) fn bound_value<I>(
        &self,
        index: usize,
        own: (SurfaceExpressionAnalysis, I),
        failed: impl Fn(&SurfaceExpressionAnalysis, &I) -> bool,
        type_value: impl FnOnce(SemanticValueType) -> (SurfaceExpressionAnalysis, I),
    ) -> BoundValue<I> {
        let (analysis, issues) = own;
        let mut own = BoundValue {
            analysis,
            issues,
            payload: None,
        };
        if failed(&own.analysis, &own.issues) {
            // The expected type of the block must not decide a call.
            let Some(action) = self.from_statements().action(index) else {
                return own;
            };
            let expected = self.context.semantic_value_from_typed_type(&action);
            let (analysis, issues) = type_value(expected);
            if !failed(&analysis, &issues) {
                own.analysis = analysis;
                own.issues = issues;
            }
            return own;
        }
        let Some(checked) = payload(&own.analysis, self.context) else {
            return own;
        };
        if !open_branch::may_have_open_position(&checked, self.context) {
            return own;
        }
        // A value that nothing fixes at all, as in `x <- Nothing`, never
        // arrives. Its name may stand for any type.
        if open_branch::is_open_position(&checked, self.context) {
            own.payload = Some(SemanticValueType {
                type_ref: TypedType::Hole,
                key: SemanticTypeKey::Invalid,
            });
            return own;
        }
        let inferred = self.from_contract();
        let Some(solved) = inferred.payload(index) else {
            return own;
        };
        let solved = self.context.semantic_value_from_typed_type(&solved);
        if typed_type_contains_hole(&solved.type_ref) {
            // A part that no statement fixes keeps the type the value gives
            // it, and the checker compares every use with that type.
            own.payload = open_branch::filled_from(&checked, &[solved], false, self.context);
            return own;
        }
        if solved == checked {
            return own;
        }
        let action = with_payload(&own.analysis, &solved.type_ref)
            .map(|action| self.context.semantic_value_from_typed_type(&action));
        if let Some(action) = action {
            let (analysis, issues) = type_value(action);
            if !failed(&analysis, &issues) {
                own.analysis = analysis;
                own.issues = issues;
                own.payload = Some(solved);
            }
        }
        own
    }

    fn from_statements(&self) -> &InferredBindings {
        self.from_statements
            .get_or_init(|| infer_do_bindings(self.items, self.result, None, self.context))
    }

    /// What the statements and the expected type of the block decide.
    fn from_contract(&self) -> &InferredBindings {
        let expected = self
            .context
            .expected()
            .and_then(|expected| arguments(&expected.type_ref)?.last())
            .filter(|payload| !typed_type_contains_hole(payload));
        let Some(expected) = expected else {
            return self.from_statements();
        };
        self.from_contract.get_or_init(|| {
            infer_do_bindings(self.items, self.result, Some(expected), self.context)
        })
    }
}

/// What running the action produces, with the identity the check gave it.
fn payload(
    action: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let type_ref = application_argument_type_from_expr(&action.value);
    let payload = arguments(&type_ref)?.last()?;
    let checked = match &action.semantic_type {
        SemanticTypeKey::NamedGeneric { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::Adt { arguments, .. }
        | SemanticTypeKey::Struct { arguments, .. } => arguments.last(),
        _ => None,
    };
    Some(
        checked
            .filter(|checked| checked.type_ref == *payload)
            .cloned()
            .unwrap_or_else(|| context.semantic_value_from_typed_type(payload)),
    )
}

fn with_payload(action: &SurfaceExpressionAnalysis, payload: &TypedType) -> Option<TypedType> {
    let mut action = application_argument_type_from_expr(&action.value);
    match &mut action {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            *arguments.last_mut()? = payload.clone();
        }
        _ => return None,
    }
    Some(action)
}

fn arguments(action: &TypedType) -> Option<&[TypedType]> {
    match action {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            Some(arguments)
        }
        _ => None,
    }
}
