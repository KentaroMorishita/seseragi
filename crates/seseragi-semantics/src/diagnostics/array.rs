use crate::typed::ArrayIssue;
use seseragi_syntax::{ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::{
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_array_diagnostic(
    issue: Option<&ArrayIssue>,
    declaration: ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(issue) = issue else {
        return;
    };
    diagnostics.push(array_diagnostic(issue, declaration, scope));
}

pub(super) fn array_diagnostic(
    issue: &ArrayIssue,
    declaration: ByteSpan,
    scope: &TypeScope,
) -> Diagnostic {
    let (message_key, primary, message, type_difference) = match issue {
        ArrayIssue::InvalidIndexReceiver { receiver, actual } => (
            "array.index-receiver-not-array".to_owned(),
            *receiver,
            format!(
                "index access requires Array<A>, received {}",
                type_label(actual)
            ),
            None,
        ),
        ArrayIssue::InvalidIndexType { index, actual, .. } => (
            "array.index-not-int".to_owned(),
            *index,
            format!("array index must be Int, received {}", type_label(actual)),
            None,
        ),
        ArrayIssue::EmptyWithoutExpectedType {
            collection,
            literal,
        } => (
            format!("{}.empty-element-type-unknown", collection.to_lowercase()),
            *literal,
            format!("add a {collection} element type annotation"),
            None,
        ),
        ArrayIssue::ElementTypeMismatch {
            collection,
            element,
            index,
            expected,
            actual,
            ..
        } => (
            format!("{}.element-type-mismatch", collection.to_lowercase()),
            *element,
            format!(
                "element {} expected {}, received {}",
                index + 1,
                type_label_pair(expected, actual, scope).0,
                type_label_pair(expected, actual, scope).1
            ),
            type_difference(expected, actual, scope),
        ),
    };
    let inference_conflict = match issue {
        ArrayIssue::ElementTypeMismatch { conflict, .. } => {
            super::inference::saved_conflict(conflict.as_deref(), scope)
        }
        ArrayIssue::InvalidIndexType { conflict, .. } => {
            super::inference::saved_conflict(Some(conflict), scope)
        }
        _ => None,
    };
    Diagnostic {
        inference_conflict,
        type_difference,
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key,
        primary: byte_range(primary),
        related: vec![RelatedDiagnostic {
            source: None,
            message,
            primary: byte_range(declaration),
        }],
        fixes: Vec::new(),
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
    use crate::semantic_diagnostics;

    #[test]
    fn accepts_empty_array_with_a_contextual_element_type() {
        let artifact =
            semantic_diagnostics("array-empty.ssrg", "pub fn empty -> Array<Int> = []\n");

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn accepts_a_persistent_list_literal_with_a_contextual_element_type() {
        let artifact = semantic_diagnostics(
            "list-literal.ssrg",
            "pub fn values -> List<Int> = `[1, 2, 3]\npub fn empty -> List<Int> = `[]\n",
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn reports_a_heterogeneous_array_element() {
        let artifact = semantic_diagnostics(
            "array-mismatch.ssrg",
            "pub fn arrays -> Array<Int> = [1, \"bad\"]\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "array.element-type-mismatch"
        );
    }

    #[test]
    fn reports_an_array_issue_inside_an_effect_do_let() {
        let artifact = semantic_diagnostics(
            "array-effect.ssrg",
            concat!(
                "pub effect fn main -> Unit\n",
                "with Console\n",
                "fails ConsoleError =\n",
                "  do {\n",
                "    let values = [1, \"bad\"]\n",
                "    println \"done\"\n",
                "  }\n",
            ),
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "array.element-type-mismatch"
        );
    }

    #[test]
    fn nested_mismatched_collections_do_not_retype_exponentially() {
        let mut array = "0".to_owned();
        for _ in 0..24 {
            array = format!("[{array}, \"a\"]");
        }
        let mut list = "0".to_owned();
        for _ in 0..20 {
            list = format!("`[{list}, \"a\"]");
        }
        for (name, source, expected_key) in [
            (
                "nested-array.ssrg",
                format!("let x = {array}\n"),
                "array.element-type-mismatch",
            ),
            (
                "nested-list.ssrg",
                format!("let x = {list}\n"),
                "list.element-type-mismatch",
            ),
        ] {
            let artifact = semantic_diagnostics(name, &source);
            assert!(
                artifact
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message_key == expected_key),
                "{artifact:#?}"
            );
        }
    }
}
