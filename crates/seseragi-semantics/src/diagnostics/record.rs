use crate::typed::RecordIssue;
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticEdit, DiagnosticFix, DiagnosticSeverity,
    RelatedDiagnostic,
};

use super::{
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_record_diagnostic(
    issue: Option<&RecordIssue>,
    declaration: ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(issue) = issue else {
        return;
    };
    diagnostics.push(record_diagnostic(issue, declaration, scope));
}

pub(super) fn record_diagnostic(
    issue: &RecordIssue,
    declaration: ByteSpan,
    scope: &TypeScope,
) -> Diagnostic {
    let (message_key, primary, message, suggestion, type_difference) = match issue {
        RecordIssue::ConstructionOnNonStruct {
            structure,
            name,
            hint,
        } => (
            "struct.construction-on-non-struct",
            *structure,
            format!("`{name}` is not a struct; {hint}"),
            None,
            None,
        ),
        RecordIssue::DuplicateField { field, name } => (
            "record.duplicate-field",
            *field,
            format!("record field `{name}` is declared more than once"),
            None,
            None,
        ),
        RecordIssue::MissingField {
            field,
            name,
            suggestion,
        } => (
            "record.field-unresolved",
            *field,
            unresolved_field_message("record type", name, suggestion.as_deref()),
            suggestion.as_deref(),
            None,
        ),
        RecordIssue::AccessOnNonRecord { receiver, actual } => (
            "record.access-on-non-record",
            *receiver,
            format!(
                "field access requires a record, received {}",
                type_label(actual)
            ),
            None,
            None,
        ),
        RecordIssue::SpreadOnNonRecord { spread, actual } => (
            "record.spread-on-non-record",
            *spread,
            format!(
                "record spread requires a record, received {}",
                type_label(actual)
            ),
            None,
            None,
        ),
        RecordIssue::SpreadOptionalField {
            spread,
            name,
            earlier,
            actual,
        } => (
            "record.spread-optional-field",
            *spread,
            format!(
                "optional field `{name}` is {} here, but {} when this spread leaves it out",
                type_label(actual),
                type_label(earlier)
            ),
            None,
            None,
        ),
        RecordIssue::UnknownStructField {
            field,
            name,
            structure,
            suggestion,
        } => (
            "struct.field-unresolved",
            *field,
            unresolved_field_message(
                &format!("struct `{structure}`"),
                name,
                suggestion.as_deref(),
            ),
            suggestion.as_deref(),
            None,
        ),
        RecordIssue::UnknownTypeMethod {
            method,
            name,
            owner,
        } => (
            "type.method-unresolved",
            *method,
            format!("type `{owner}` has no method `{name}`"),
            None,
            None,
        ),
        RecordIssue::MissingStructField { structure, name } => (
            "struct.field-missing",
            *structure,
            format!("struct construction is missing required field `{name}`"),
            None,
            None,
        ),
        RecordIssue::StructRepresentationPrivate { structure, name } => (
            "struct.representation-private",
            *structure,
            format!("struct `{name}` representation is private to its defining module"),
            None,
            None,
        ),
        RecordIssue::StructTypeArgumentArity {
            structure,
            name,
            expected,
            actual,
        } => (
            "struct.type-argument-arity-mismatch",
            *structure,
            format!("struct `{name}` requires {expected} type arguments, received {actual}"),
            None,
            None,
        ),
        RecordIssue::StructTypeArgumentsUnresolved { structure, name } => (
            "struct.type-arguments-unresolved",
            *structure,
            format!(
                "struct `{name}` type arguments cannot be inferred from its fields or expected type"
            ),
            None,
            None,
        ),
        RecordIssue::StructFieldType {
            field,
            name,
            expected,
            actual,
            ..
        } => (
            "struct.field-type-mismatch",
            *field,
            format!(
                "struct field `{name}` requires {}, received {}",
                type_label_pair(expected, actual, scope).0,
                type_label_pair(expected, actual, scope).1
            ),
            None,
            type_difference(expected, actual, scope),
        ),
        RecordIssue::StructSpreadType {
            spread,
            expected,
            actual,
            ..
        } => (
            "struct.spread-type-mismatch",
            *spread,
            format!(
                "struct update requires {}, received {}",
                type_label_pair(expected, actual, scope).0,
                type_label_pair(expected, actual, scope).1
            ),
            None,
            type_difference(expected, actual, scope),
        ),
        RecordIssue::StructSpreadPosition { spread } => (
            "struct.spread-not-first",
            *spread,
            "struct spread must be the first item".to_owned(),
            None,
            None,
        ),
        RecordIssue::MultipleStructSpreads { spread } => (
            "struct.multiple-spreads",
            *spread,
            "struct construction accepts at most one spread".to_owned(),
            None,
            None,
        ),
    };
    let inference_conflict = match issue {
        RecordIssue::StructFieldType { conflict, .. }
        | RecordIssue::StructSpreadType { conflict, .. } => {
            super::inference::saved_conflict(conflict.as_deref(), scope)
        }
        _ => None,
    };
    Diagnostic {
        inference_conflict,
        type_difference,
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key.to_owned(),
        primary: byte_range(primary),
        related: vec![RelatedDiagnostic {
            source: None,
            message,
            primary: byte_range(declaration),
        }],
        fixes: suggestion
            .map(|suggestion| DiagnosticFix {
                title: format!("Replace with `{suggestion}`"),
                edits: vec![DiagnosticEdit {
                    range: byte_range(primary),
                    replacement: suggestion.to_owned(),
                }],
            })
            .into_iter()
            .collect(),
    }
}

fn unresolved_field_message(owner: &str, name: &str, suggestion: Option<&str>) -> String {
    match suggestion {
        Some(suggestion) => {
            format!("{owner} has no field `{name}`; did you mean `{suggestion}`?")
        }
        None => format!("{owner} has no field `{name}`"),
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
    fn accepts_record_width_subtyping_and_required_field_access() {
        let artifact = semantic_diagnostics(
            "record-width.ssrg",
            concat!(
                "fn displayName user: { name: String } -> String = user.name\n",
                "pub fn answer -> String = displayName { name: \"Mio\", score: 42 }\n",
            ),
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn types_optional_field_access_as_maybe() {
        let artifact = semantic_diagnostics(
            "record-optional.ssrg",
            "pub fn optionalId user: { id?: String } -> Maybe<String> = user.id\n",
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn accepts_direct_curried_and_nested_callable_fields() {
        for source in [
            "fn identity value: Int -> Int = value\nlet record: {apply: Int -> Int} = {apply: identity}\npub effect fn main = println (show (record.apply 42))\n",
            "fn invoke<A> record: {apply: A -> A} -> value: A -> A = record.apply value\n",
            "fn add a: Int -> b: Int -> Int = a + b\nlet nested = {inner: {apply: add}}\nlet partial = nested.inner.apply 20\npub fn result -> Int = partial 22\n",
        ] {
            let artifact = semantic_diagnostics("callable-field.ssrg", source);
            assert!(artifact.diagnostics.is_empty(), "{source}\n{artifact:#?}");
        }
    }

    #[test]
    fn reports_a_callable_field_argument_mismatch_at_the_argument() {
        let source = "fn identity value: Int -> Int = value\nlet record: {apply: Int -> Int} = {apply: identity}\npub effect fn main = println (show (record.apply \"wrong\"))\n";
        let artifact = semantic_diagnostics("callable-field-invalid.ssrg", source);
        let diagnostic = artifact
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message_key == "call.argument-type-mismatch")
            .unwrap_or_else(|| panic!("{artifact:#?}"));
        assert_eq!(
            &source[diagnostic.primary.start..diagnostic.primary.end],
            "\"wrong\""
        );
        assert!(
            !artifact
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message_key == "instance.missing"),
            "{artifact:#?}"
        );
    }

    #[test]
    fn reports_invalid_record_construction_and_access() {
        for (source, expected) in [
            (
                "pub fn bad -> { name: String } = { name: \"A\", name: \"B\" }\n",
                "record.duplicate-field",
            ),
            (
                "pub fn bad user: { name: String } -> String = user.age\n",
                "record.field-unresolved",
            ),
            (
                "pub fn bad -> String = 42.name\n",
                "record.access-on-non-record",
            ),
            (
                "pub fn bad -> { name: String } = { ...42, name: \"A\" }\n",
                "record.spread-on-non-record",
            ),
        ] {
            let artifact = semantic_diagnostics("record-invalid.ssrg", source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(artifact.diagnostics[0].message_key, expected);
        }
    }

    #[test]
    fn accepts_nominal_struct_construction_update_access_and_pattern() {
        let artifact = semantic_diagnostics(
            "struct-user.ssrg",
            concat!(
                "pub struct User { name: String, score: Int }\n",
                "fn rename user: User -> User = User { ...user, name: \"Mio\" }\n",
                "fn display user: User -> String = match user { User { name } -> name }\n",
                "pub fn answer -> String = User { name: \"Aki\", score: 42 } |> rename |> display\n",
            ),
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn infers_generic_struct_arguments_from_fields_and_spread_updates() {
        let artifact = semantic_diagnostics(
            "struct-box.ssrg",
            concat!(
                "pub struct Box<A> { value: A }\n",
                "let inferred = Box { value: 42 }\n",
                "fn replace<A> value: A -> box: Box<A> -> Box<A> = Box { ...box, value }\n",
                "fn unwrap<A> box: Box<A> -> A = box.value\n",
                "pub fn answer -> Int = inferred |> replace 42 |> unwrap\n",
            ),
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn accepts_explicit_struct_arguments_when_fields_cannot_infer_them() {
        let artifact = semantic_diagnostics(
            "struct-marker.ssrg",
            concat!(
                "pub struct Marker<A> { label: String }\n",
                "let marker = Marker<Int> { label: \"ready\" }\n",
                "fn keep value: Marker<Int> -> Marker<Int> = value\n",
                "let kept = keep marker\n",
            ),
        );

        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
    }

    #[test]
    fn validates_explicit_struct_argument_arity_and_field_types() {
        for (source, expected) in [
            (
                concat!(
                    "pub struct Box<A> { value: A }\n",
                    "let bad = Box<String> { value: 42 }\n",
                ),
                "struct.field-type-mismatch",
            ),
            (
                concat!(
                    "pub struct Box<A> { value: A }\n",
                    "let bad = Box<> { value: 42 }\n",
                ),
                "struct.type-argument-arity-mismatch",
            ),
            (
                concat!(
                    "pub struct Box<A> { value: A }\n",
                    "let bad = Box<Int, String> { value: 42 }\n",
                ),
                "struct.type-argument-arity-mismatch",
            ),
            (
                concat!(
                    "pub struct Box<A> { value: A }\n",
                    "let bad = Box<_> { value: 42 }\n",
                ),
                "struct.type-arguments-unresolved",
            ),
        ] {
            let artifact = semantic_diagnostics("struct-explicit-invalid.ssrg", source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(artifact.diagnostics[0].message_key, expected);
        }
    }

    #[test]
    fn reports_conflicting_or_unresolved_generic_struct_arguments() {
        for (source, expected) in [
            (
                concat!(
                    "pub struct Pair<A> { left: A, right: A }\n",
                    "let bad = Pair { left: 1, right: \"two\" }\n",
                ),
                "struct.field-type-mismatch",
            ),
            (
                concat!(
                    "pub struct Marker<A> { label: String }\n",
                    "let bad = Marker { label: \"unknown\" }\n",
                ),
                "struct.type-arguments-unresolved",
            ),
        ] {
            let artifact = semantic_diagnostics("struct-generic-invalid.ssrg", source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(artifact.diagnostics[0].message_key, expected);
        }
    }

    #[test]
    fn reports_nominal_struct_construction_errors() {
        for (source, expected) in [
            (
                "pub struct User { name: String, score: Int }\npub fn bad -> User = User { name: \"A\" }\n",
                "struct.field-missing",
            ),
            (
                "pub struct User { name: String }\npub fn bad -> User = User { name: 42 }\n",
                "struct.field-type-mismatch",
            ),
            (
                "pub struct User { name: String }\npub fn bad -> User = User { age: \"A\", name: \"B\" }\n",
                "struct.field-unresolved",
            ),
            (
                "pub struct User { name: String }\npub struct Team { name: String }\npub fn bad team: Team -> User = User { ...team }\n",
                "struct.spread-type-mismatch",
            ),
        ] {
            let artifact = semantic_diagnostics("struct-invalid.ssrg", source);
            assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(artifact.diagnostics[0].message_key, expected);
        }
    }

    #[test]
    fn suggests_and_fixes_a_close_struct_field_spelling() {
        let artifact = semantic_diagnostics(
            "struct-field-suggestion.ssrg",
            concat!(
                "pub struct User { name: String }\n",
                "pub fn bad -> User = User { nmae: \"A\" }\n",
            ),
        );

        assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
        let diagnostic = &artifact.diagnostics[0];
        assert_eq!(diagnostic.message_key, "struct.field-unresolved");
        assert!(diagnostic.related[0]
            .message
            .contains("did you mean `name`"));
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(diagnostic.fixes[0].edits[0].replacement, "name");
    }

    #[test]
    fn reading_a_missing_struct_field_reports_the_struct() {
        let artifact = semantic_diagnostics(
            "struct-field-read.ssrg",
            concat!(
                "pub struct User { name: String }\n",
                "pub fn bad user: User -> String = user.nmae\n",
            ),
        );

        assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
        let diagnostic = &artifact.diagnostics[0];
        assert_eq!(diagnostic.code, "SES-T0101");
        assert_eq!(diagnostic.message_key, "struct.field-unresolved");
        assert!(diagnostic.related[0]
            .message
            .contains("struct `User` has no field `nmae`; did you mean `name`?"));
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(diagnostic.fixes[0].edits[0].replacement, "name");
    }
}
