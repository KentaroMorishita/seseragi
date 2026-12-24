//! The fixes that add the missing arms of a match (spec 12.15). The type
//! checker knows the arms but not how the source is laid out, so the arms are
//! first written one per line at the closing brace and laid out here.
use crate::typed::MissingPattern;
use seseragi_syntax::{ByteRange, ByteSpan, Diagnostic, DiagnosticEdit, DiagnosticFix};

/// The arms to add before the closing brace of `expression`. A catch-all hides
/// the missing patterns, so it comes last.
pub(super) fn fixes(
    expression: ByteSpan,
    missing: &[MissingPattern],
    more_missing: bool,
) -> Vec<DiagnosticFix> {
    let brace = expression.end - 1;
    let fix = |title: &str, arms: String| DiagnosticFix {
        title: title.to_owned(),
        edits: vec![DiagnosticEdit {
            range: ByteRange {
                start: brace,
                end: brace,
            },
            replacement: arms,
        }],
    };
    let mut fixes = Vec::new();
    let only_catch_all = matches!(missing, [pattern] if pattern.text == "_");
    if !more_missing && !only_catch_all && missing.iter().all(|pattern| pattern.in_scope) {
        let arms = missing
            .iter()
            .map(|pattern| format!("{} -> todo \"handle {}\"", pattern.text, pattern.subject))
            .collect::<Vec<_>>();
        fixes.push(fix("Add the missing arms", arms.join("\n")));
    }
    fixes.push(fix(
        "Add a catch-all arm",
        "_ -> todo \"handle the other values\"".to_owned(),
    ));
    fixes
}

/// Moves the arms of `fixes` after the last arm, in the layout of the match.
pub(super) fn lay_out_arms(diagnostics: &mut [Diagnostic], source: &str) {
    for diagnostic in diagnostics
        .iter_mut()
        .filter(|diagnostic| diagnostic.message_key == "match.non-exhaustive")
    {
        for edit in diagnostic.fixes.iter_mut().flat_map(|fix| &mut fix.edits) {
            let (start, replacement) = laid_out(source, edit.range.start, edit.replacement.lines());
            edit.range = ByteRange { start, end: start };
            edit.replacement = replacement;
        }
    }
}

fn laid_out<'a>(
    source: &str,
    brace: usize,
    arms: impl Iterator<Item = &'a str>,
) -> (usize, String) {
    let before = &source[..brace];
    let line = before.rfind('\n').map_or(0, |newline| newline + 1);
    let indent = &before[line..];
    if line > 0 && indent.trim().is_empty() {
        // The brace has its own line: comments after the last arm stay above.
        let newline = if before[..line].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let arms = arms.map(|arm| format!("{indent}  {arm}{newline}"));
        return (line, arms.collect());
    }
    let body = before.trim_end();
    let arms = arms.collect::<Vec<_>>().join("; ");
    let separator = if body.ends_with(['{', ';']) {
        " "
    } else {
        "; "
    };
    let space = if body.len() == before.len() { " " } else { "" };
    (body.len(), format!("{separator}{arms}{space}"))
}

#[cfg(test)]
mod tests {
    use crate::semantic_diagnostics;

    /// The missing patterns of the only match, and the source after its first
    /// fix.
    fn fixed(source: &str) -> (String, String) {
        let artifact = semantic_diagnostics("main.ssrg", source);
        let [diagnostic] = artifact.diagnostics.as_slice() else {
            panic!("expected one diagnostic: {:#?}", artifact.diagnostics);
        };
        assert_eq!(diagnostic.code, "SES-T0301");
        let missing = diagnostic.related[0]
            .message
            .strip_prefix("missing patterns: ")
            .expect("the missing patterns")
            .to_owned();
        let mut output = source.to_owned();
        for edit in &diagnostic.fixes[0].edits {
            output.replace_range(edit.range.start..edit.range.end, &edit.replacement);
        }
        let remaining = semantic_diagnostics("main.ssrg", output.as_str());
        assert!(
            remaining
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code == "SES-T0001"),
            "{output}\n{:#?}",
            remaining.diagnostics
        );
        (missing, output)
    }

    const COLOR: &str = "pub type Color = | Red | Green | Blue Int\n";

    #[test]
    fn adds_every_missing_constructor_in_declaration_order() {
        let (missing, output) = fixed(&format!(
            "{COLOR}pub fn name c: Color -> Int = match c {{\n  Green -> 1 // one\n  // keep\n}}\n"
        ));
        assert_eq!(missing, "Red, Blue _");
        assert_eq!(
            output,
            format!(
                "{COLOR}pub fn name c: Color -> Int = match c {{\n  Green -> 1 // one\n  // keep\n  Red -> todo \"handle Red\"\n  Blue _ -> todo \"handle Blue\"\n}}\n"
            )
        );
    }

    #[test]
    fn keeps_the_layout_of_the_match() {
        for (body, expected) in [
            (
                "{ True -> 1 }",
                "{ True -> 1; False -> todo \"handle False\" }",
            ),
            (
                "{ True -> 1; }",
                "{ True -> 1; False -> todo \"handle False\" }",
            ),
            (
                "{}",
                "{ False -> todo \"handle False\"; True -> todo \"handle True\" }",
            ),
            (
                "{\r\n  True -> 1\r\n}",
                "{\r\n  True -> 1\r\n  False -> todo \"handle False\"\r\n}",
            ),
            (
                "{\n  True -> 1 }",
                "{\n  True -> 1; False -> todo \"handle False\" }",
            ),
        ] {
            let (_, output) = fixed(&format!("pub fn f b: Bool -> Int = match b {body}\n"));
            assert_eq!(
                output,
                format!("pub fn f b: Bool -> Int = match b {expected}\n")
            );
        }
    }

    #[test]
    fn a_guarded_arm_does_not_cover_its_constructor() {
        let (missing, _) = fixed("pub fn f b: Bool -> Int = match b { True when b -> 1 }\n");
        assert_eq!(missing, "False, True");
    }

    #[test]
    fn expands_only_as_deep_as_the_arms() {
        for (parameter, arms, expected) in [
            (
                "Maybe<Color>",
                "Just Red -> 1",
                "Nothing, Just Green, Just Blue _",
            ),
            (
                "Either<Color, Bool>",
                "Left Red -> 1",
                "Left Green, Left Blue _, Right _",
            ),
            (
                "(Bool, Color)",
                "(True, Red) -> 1",
                "(False, _), (True, Green), (True, Blue _)",
            ),
            (
                "{ on: Bool, n: Int }",
                "{ on: True } -> 1",
                "{ on: False, n: _ }",
            ),
            (
                "{ on?: Bool }",
                "{ on?: Just True } -> 1",
                "{ on?: Nothing }, { on?: Just False }",
            ),
            (
                "Maybe<{ on: Bool }>",
                "Just ({ on: True }) -> 1",
                "Nothing, Just ({ on: False })",
            ),
            ("P", "P { on: True } -> 1", "P { on: False, n: _ }"),
            (
                "Maybe<P>",
                "Just P { on: True } -> 1",
                "Nothing, Just P { on: False, n: _ }",
            ),
            ("List<Bool>", "`[] -> 1", "`[_, ..._]"),
        ] {
            let (missing, _) = fixed(&format!(
                "{COLOR}pub struct P {{ on: Bool, n: Int }}\npub fn f v: {parameter} -> Int = match v {{ {arms} }}\n"
            ));
            assert_eq!(missing, expected, "{parameter}");
        }
    }

    #[test]
    fn an_infinite_type_gets_only_a_catch_all() {
        let source = "pub fn f n: Int -> Int = match n { 1 -> 1 }\n";
        let (missing, output) = fixed(source);
        assert_eq!(missing, "_");
        assert_eq!(
            output,
            "pub fn f n: Int -> Int = match n { 1 -> 1; _ -> todo \"handle the other values\" }\n"
        );
        assert_eq!(
            semantic_diagnostics("main.ssrg", source).diagnostics[0]
                .fixes
                .len(),
            1
        );
    }

    #[test]
    fn too_many_missing_patterns_are_not_listed_as_arms() {
        let variants = (0..40)
            .map(|index| format!(" | V{index}"))
            .collect::<String>();
        let source =
            format!("pub type Many ={variants}\npub fn f v: Many -> Int = match v {{ V0 -> 1 }}\n");
        let (missing, _) = fixed(&source);
        assert!(missing.starts_with("V1, V2,") && missing.ends_with("V32, and more"));
    }
}
