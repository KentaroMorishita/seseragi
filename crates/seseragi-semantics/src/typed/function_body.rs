use super::type_ref::{inferred_type_from_expr, typed_type_contains_hole};
use crate::{TypedExpr, TypedType};
use seseragi_syntax::ByteSpan;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FunctionBodyIssue {
    pub(crate) annotation: ByteSpan,
    pub(crate) body: ByteSpan,
    pub(crate) expected: TypedType,
    pub(crate) actual: TypedType,
}

pub(crate) fn function_body_issue(
    body: Option<&TypedExpr>,
    body_span: Option<ByteSpan>,
    annotation: ByteSpan,
    expected: &TypedType,
    semantically_compatible: bool,
) -> Option<FunctionBodyIssue> {
    let body = body?;
    let expected = expected.clone();
    let actual = inferred_type_from_expr(body);
    // Equal display types must not override incompatible nominal identities.
    if typed_type_contains_hole(&expected)
        || typed_type_contains_hole(&actual)
        || semantically_compatible
    {
        return None;
    }

    Some(FunctionBodyIssue {
        annotation,
        body: body_span?,
        expected,
        actual,
    })
}
