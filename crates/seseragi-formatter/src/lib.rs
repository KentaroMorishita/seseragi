//! Canonical source layout over the shared lossless syntax artifacts.
//!
//! This crate has no grammar of its own and assigns no operator precedence. It
//! renders the shared lossless token/CST artifacts into a deterministic layout:
//! two-space indentation, normalized token spacing, compact groups that fit
//! the requested source width, and stable structural breaks for signatures,
//! operator chains, collections, and nested blocks. Token order and
//! non-trivia spelling are preserved.

mod continuation;
mod layout;
mod range;
pub use range::{format_cst_range, FormatEdit};

use seseragi_syntax::{lex, parse_cst_from_tokens, CstArtifact, CstNode, TokenStream};

pub const DEFAULT_LINE_WIDTH: usize = 88;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatOptions {
    pub line_width: usize,
}

impl FormatOptions {
    pub const fn new(line_width: usize) -> Self {
        Self { line_width }
    }
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self::new(DEFAULT_LINE_WIDTH)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormattedSource {
    pub text: String,
    pub changed: bool,
}

/// Formats artifacts produced from the same source snapshot.
///
/// A recovery tree is returned byte-for-byte. Product adapters can choose to
/// report the shared parser diagnostics; the core formatter itself guarantees
/// that an error node never causes tokens to be inserted, deleted, or moved.
pub fn format_cst(tokens: &TokenStream, cst: &CstArtifact) -> FormattedSource {
    format_cst_with_options(tokens, cst, FormatOptions::default())
}

pub fn format_cst_with_options(
    tokens: &TokenStream,
    cst: &CstArtifact,
    options: FormatOptions,
) -> FormattedSource {
    let original = tokens.reconstructed_text();
    if !is_complete(cst) {
        return FormattedSource {
            text: original,
            changed: false,
        };
    }

    let text = settled_layout(tokens, cst, options.line_width);
    FormattedSource {
        changed: text != original,
        text,
    }
}

/// How often a layout is laid out again at most. Every known source settles
/// after the first time.
const RELAYOUT_LIMIT: usize = 4;

/// Lays out a module until its layout no longer changes, so that formatting
/// the result again leaves it as it is. One layout chooses some breaks by the
/// lines of the source, and splitting a long line can make room for a group
/// that it opened. A source that is already formatted is laid out only once.
fn settled_layout(tokens: &TokenStream, cst: &CstArtifact, line_width: usize) -> String {
    let mut text = layout::format_valid_module(tokens, cst, line_width);
    if !is_complete(cst) || text == tokens.reconstructed_text() {
        return text;
    }
    for _ in 0..RELAYOUT_LIMIT {
        let tokens = lex(tokens.source.clone(), &text);
        let cst = parse_cst_from_tokens(tokens.clone());
        if !is_complete(&cst) {
            break;
        }
        let next = layout::format_valid_module(&tokens, &cst, line_width);
        if next == text {
            break;
        }
        text = next;
    }
    text
}

fn is_complete(cst: &CstArtifact) -> bool {
    cst.errors.is_empty() && cst.missing.is_empty() && !has_error_node(&cst.root)
}

/// Whether the tree recovered from an error, such as a match arm that has no
/// body: its lines may only read the same way as they are written.
fn has_error_node(node: &CstNode) -> bool {
    node.kind == "complete-error" || node.children.iter().any(has_error_node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use seseragi_syntax::{lex, parse_cst_from_tokens, TokenKind};

    fn format(source: &str) -> FormattedSource {
        let tokens = lex("main.ssrg", source);
        let cst = parse_cst_from_tokens(tokens.clone());
        format_cst(&tokens, &cst)
    }

    #[test]
    fn separates_top_level_declarations_with_their_comments() {
        for (before, after) in [
            ("let a = 1", "let b = 2"),
            ("fn a x: Int -> Int = x", "fn b x: Int -> Int = x"),
            ("let a = 1 // first", "// next\n/// Second\nlet b = 2"),
        ] {
            let expected = format!("{before}\n\n{after}\n");
            for gap in ["\n", "\n\n", "\n\n\n"] {
                assert_safe_and_converged_fixture(&format!("{before}{gap}{after}\n"), &expected);
            }
        }
    }

    #[test]
    fn keeps_adjacent_local_bindings_together() {
        let source = "let result = {\n  let a = 1\n  let b = 2\n  a + b\n}\n";
        assert_safe_and_converged_fixture(source, source);
    }

    #[test]
    fn preserves_import_groups_with_and_without_blank_lines() {
        for gap in ["\n", "\n\n"] {
            for prefix in ["", "pub "] {
                for comment in ["", "// next\n"] {
                    let source = format!(
                        "import {{ a }} from \"one\"{gap}{comment}{prefix}import {{ b }} from \"two\"\n"
                    );
                    assert_safe_and_converged_fixture(&source, &source);
                }
            }
        }
    }

    #[test]
    fn short_imports_ignore_optional_breaks() {
        for (input, expected) in [
            ("*\n  as math", "* as math"),
            ("{ pi\n  as circle }", "{ pi as circle }"),
            ("{ pi as\n  circle }", "{ pi as circle }"),
            ("{\n  pi as circle\n}", "{ pi as circle }"),
            ("{\n  tau,\n  pi as circle\n}", "{ tau, pi as circle }"),
        ] {
            for prefix in ["import", "pub import"] {
                let module =
                    |items: &str| format!("{prefix} {items} from \"std/math\"\n\nlet x = 1\n");
                assert_safe_and_converged_fixture(&module(input), &module(expected));
            }
        }
    }

    #[test]
    fn imports_keep_comments_and_wrap_long_lists() {
        let commented =
            "import {\n  pi, // keep\n  tau as turn\n} from \"std/math\"\n\nlet x = 1\n";
        assert_safe_and_converged_fixture(commented, commented);
        let long = "import { alpha, beta, gamma, delta, epsilon, zeta, eta, theta, veryLongImportedName } from \"./long-module\"\n";
        let wrapped = format(long).text;
        assert!(wrapped.starts_with("import {\n"));
        assert_safe_and_converged_fixture(&long.replace("beta,", "beta,\n"), &wrapped);
    }

    #[test]
    fn qualified_explicit_type_arguments_keep_their_application_delimiters() {
        for source in [
            "let f = api.apply<api.Query, Int> value\n",
            "let f = api.apply<deep.api.Query<Int>, api.Row<Bool>> value\n",
            "let less = left < api.limit\n",
            "let less = left < api.Type > right\n",
            "let f = effects.defer<{}, Error, Int> value\n",
            "let f = defer<{ name: String }, Int> value\n",
        ] {
            assert_safe_and_converged_fixture(source, source);
        }
    }

    #[test]
    fn nested_do_closers_stay_with_their_blocks() {
        assert_safe_and_converged_fixture(
            include_str!("../tests/fixtures/nested-do-closers.input.ssrg"),
            include_str!("../tests/fixtures/nested-do-closers.expected.ssrg"),
        );
    }

    fn format_with_width(source: &str, line_width: usize) -> FormattedSource {
        let tokens = lex("main.ssrg", source);
        let cst = parse_cst_from_tokens(tokens.clone());
        format_cst_with_options(&tokens, &cst, FormatOptions::new(line_width))
    }

    fn assert_safe_and_converged_fixture(input: &str, expected: &str) {
        let original_tokens = lex("input.ssrg", input);
        let original_cst = parse_cst_from_tokens(original_tokens.clone());
        assert!(original_cst.errors.is_empty(), "{:#?}", original_cst.errors);
        assert!(
            original_cst.missing.is_empty(),
            "{:#?}",
            original_cst.missing
        );

        let first = format(input);
        assert_eq!(first.text, expected);

        let formatted_tokens = lex("formatted.ssrg", &first.text);
        let formatted_cst = parse_cst_from_tokens(formatted_tokens.clone());
        assert!(
            formatted_cst.errors.is_empty(),
            "{:#?}",
            formatted_cst.errors
        );
        assert!(
            formatted_cst.missing.is_empty(),
            "{:#?}",
            formatted_cst.missing
        );

        let non_trivia = |tokens: &TokenStream| {
            tokens
                .tokens
                .iter()
                .filter(|token| {
                    !matches!(
                        token.kind,
                        TokenKind::TriviaSpace | TokenKind::TriviaNewline | TokenKind::Eof
                    )
                })
                .map(|token| (token.kind, token.raw.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(non_trivia(&formatted_tokens), non_trivia(&original_tokens));

        let second = format(&first.text);
        assert!(!second.changed, "{}", second.text);
        assert_eq!(second.text, first.text);
    }

    #[test]
    fn preserves_nested_match_arm_boundaries() {
        assert_safe_and_converged_fixture(
            include_str!("../tests/fixtures/nested-match-arm-boundaries.input.ssrg"),
            include_str!("../tests/fixtures/nested-match-arm-boundaries.expected.ssrg"),
        );
    }

    #[test]
    fn converges_record_field_inline_match_in_one_pass() {
        assert_safe_and_converged_fixture(
            include_str!("../tests/fixtures/record-field-inline-match.input.ssrg"),
            include_str!("../tests/fixtures/record-field-inline-match.expected.ssrg"),
        );
    }

    #[test]
    fn wraps_inline_lambda_bindings_without_breaking_application_indentation() {
        let source = "let example = effects.defer (\\_ -> { let result = benchmark.blackBox (values |> map (\\x -> x + 1) |> arrays.filter (\\x -> x > 2) |> reduce 0 (+)); effects.succeed () })\n";
        assert!(seseragi_syntax::parse_diagnostics("inline.ssrg", source)
            .diagnostics
            .is_empty());
        for width in [40, 60, 88, 120] {
            let formatted = format_with_width(source, width);
            assert!(
                seseragi_syntax::parse_diagnostics("inline.ssrg", &formatted.text)
                    .diagnostics
                    .is_empty(),
                "width {width}: {}",
                formatted.text
            );
            assert_eq!(
                format_with_width(&formatted.text, width).text,
                formatted.text
            );
        }
    }

    #[test]
    fn preserves_record_and_effect_row_braces_in_long_sample_lines() {
        for source in [
            include_str!("../../../examples/samples/html-components/main.ssrg"),
            include_str!(
                "../../../examples/spec/fixtures/projects/typeclass-operator-parity/src/main.ssrg"
            ),
        ] {
            assert_eq!(format(source).text, source);
        }
    }

    #[test]
    fn keeps_callback_lifetimes_readable() {
        let source = concat!(
            "foreign \"typescript\" from \"./host.mjs\" {\n",
            "  opaque type OnRegistration\n",
            "  task fn on listener: retained (String -> Unit) -> OnRegistration\n",
            "  task fn off registration: OnRegistration -> Unit = release on method \"off\"\n",
            "  task fn each visit: until-settled (String -> Unit) -> Unit\n",
            "  pure fn once visit: during-call (String -> Unit) -> Unit\n",
            "}\n",
        );
        for width in [40, 88] {
            let formatted = format_with_width(source, width).text;
            assert_eq!(format_with_width(&formatted, width).text, formatted);
            assert!(formatted.contains("until-settled (") && formatted.contains("during-call ("));
            assert!(
                seseragi_syntax::parse_diagnostics("lifetime.ssrg", &formatted)
                    .diagnostics
                    .is_empty(),
                "{formatted}"
            );
        }
        assert_eq!(
            format("let rest = until-settled\n").text,
            "let rest = until - settled\n"
        );
    }

    #[test]
    fn preserves_list_cons_and_type_annotation_spacing() {
        let source = "pub let values:List<Int> =1:2:3:`[]\n";
        for width in [20, 88] {
            let formatted = format_with_width(source, width);
            assert_eq!(
                format_with_width(&formatted.text, width).text,
                formatted.text
            );
            assert_eq!(formatted.text.matches(':').count(), 4);
            assert!(
                seseragi_syntax::parse_diagnostics("cons.ssrg", &formatted.text)
                    .diagnostics
                    .is_empty()
            );
        }
    }

    #[test]
    fn preserves_right_associative_maybe_fallback_layout() {
        let source = "let display = cached??requested??\"anonymous\"\n";
        for width in [20, 88] {
            let formatted = format_with_width(source, width);
            assert_eq!(
                format_with_width(&formatted.text, width).text,
                formatted.text
            );
            assert_eq!(formatted.text.matches("??").count(), 2);
            assert!(
                seseragi_syntax::parse_diagnostics("fallback.ssrg", &formatted.text)
                    .diagnostics
                    .is_empty()
            );
        }
    }

    #[test]
    fn preserves_char_literal_spelling_and_apostrophe_application() {
        let source = r"let account'='瀬'
let result=(account','\u{03BB}','\'','\\')
";
        for width in [20, 88] {
            let formatted = format_with_width(source, width);
            assert_eq!(
                format_with_width(&formatted.text, width).text,
                formatted.text
            );
            for spelling in ["account'", "'瀬'", r"'\u{03BB}'", r"'\''", r"'\\'"] {
                assert!(formatted.text.contains(spelling), "{}", formatted.text);
            }
            assert!(
                seseragi_syntax::parse_diagnostics("char.ssrg", &formatted.text)
                    .diagnostics
                    .is_empty()
            );
        }
    }

    #[test]
    fn keeps_index_adjacency_distinct_from_array_application() {
        let source = "let values=[1,2,3]\nlet selected=values[ 1 ]\nlet applied=read [1,2]\nlet nested=([values])[0]\n";
        for width in [20, 88] {
            let formatted = format_with_width(source, width);
            assert!(formatted.text.contains("values[1]"), "{}", formatted.text);
            assert!(formatted.text.contains("read ["), "{}", formatted.text);
            assert_eq!(
                format_with_width(&formatted.text, width).text,
                formatted.text
            );
        }
    }

    #[test]
    fn default_options_are_byte_identical_to_the_legacy_entrypoint() {
        let input = include_str!("../tests/fixtures/canonical-layout.input.ssrg");

        assert_eq!(format(input), format_with_width(input, DEFAULT_LINE_WIDTH));
    }

    #[test]
    fn applies_narrow_width_at_structural_boundaries_and_converges() {
        let source = concat!(
            "pub effect fn main userName: String -> Unit with Console fails AppError = do {\n",
            "  println userName\n",
            "}\n",
            "\n",
            "let labels = [\"formatter\", \"playground\", \"curriculum\", \"diagnostics\"]\n",
        );

        let wide = format_with_width(source, 88);
        let narrow = format_with_width(source, 48);

        assert_ne!(narrow.text, wide.text);
        assert!(narrow.text.contains("\nwith Console\n"), "{}", narrow.text);
        assert!(narrow.text.contains("[\n"), "{}", narrow.text);
        assert!(narrow.text.contains("  \"formatter\","), "{}", narrow.text);

        let converged = format_with_width(&narrow.text, 48);
        assert!(!converged.changed, "{}", converged.text);
        assert_eq!(converged.text, narrow.text);
    }

    #[test]
    fn narrow_options_preserve_unsplittable_tokens_and_complex_surface_idempotence() {
        let source = concat!(
            "let endpoint = \"https://example.test/a-single-token-that-is-longer-than-forty-eight-columns\"\n",
            "\n",
            include_str!("../tests/fixtures/style-contract.expected.ssrg"),
        );

        let narrow = format_with_width(source, 48);
        assert!(narrow.text.contains(
            "https://example.test/a-single-token-that-is-longer-than-forty-eight-columns"
        ));
        let converged = format_with_width(&narrow.text, 48);
        assert!(!converged.changed, "{}", converged.text);
        assert_eq!(converged.text, narrow.text);
    }

    #[test]
    fn formats_the_golden_layout_corpus_and_converges() {
        let input = include_str!("../tests/fixtures/canonical-layout.input.ssrg");
        let expected = include_str!("../tests/fixtures/canonical-layout.expected.ssrg");

        let first = format(input);
        assert!(first.changed);
        assert_eq!(first.text, expected);

        let second = format(expected);
        assert!(!second.changed, "{}", second.text);
        assert_eq!(second.text, expected);
    }

    #[test]
    fn enforces_the_full_style_contract_and_converges() {
        let input = include_str!("../tests/fixtures/style-contract.input.ssrg");
        let expected = include_str!("../tests/fixtures/style-contract.expected.ssrg");

        let first = format(input);
        assert!(first.changed);
        assert_eq!(first.text, expected);

        let formatted_tokens = lex("formatted.ssrg", &first.text);
        let formatted_cst = parse_cst_from_tokens(formatted_tokens);
        assert!(
            formatted_cst.errors.is_empty(),
            "{:#?}",
            formatted_cst.errors
        );
        assert!(
            formatted_cst.missing.is_empty(),
            "{:#?}",
            formatted_cst.missing
        );

        let second = format(expected);
        assert!(!second.changed, "{}", second.text);
        assert_eq!(second.text, expected);
    }

    #[test]
    fn dogfood_indentation_preserves_declaration_and_branch_boundaries() {
        let input = include_str!("../tests/fixtures/dogfood-indentation.input.ssrg");
        let expected = include_str!("../tests/fixtures/dogfood-indentation.expected.ssrg");
        for source in [input.to_owned(), input.replace('\n', "\r\n")] {
            let formatted = format(&source);
            assert_eq!(formatted.text, expected);
            assert_eq!(format(&formatted.text).text, expected);
            assert_eq!(format(&format(&formatted.text).text).text, expected);
        }
        let tight = input.replace("\n\n//", "\n//");
        assert_eq!(format(&tight).text, expected);
    }

    #[test]
    fn preserves_foreign_member_boundaries() {
        let source = concat!(
            "foreign \"typescript\" from \"../host/logical.mjs\" {\n",
            "  pure fn check label: String -> value: Bool -> Bool\n",
            "  pure fn explode label: String -> Bool\n",
            "}\n",
            "\n",
            "pub let result = False && explode \"unreachable\"\n",
        );

        let formatted = format(source);
        assert!(!formatted.changed, "{}", formatted.text);
        assert_eq!(formatted.text, source);
    }

    #[test]
    fn keeps_leading_comments_with_implementation_members() {
        for header in ["impl Score", "instance Count<Score>"] {
            let input = format!(
                "{header} {{\n  /// First\n  fn one x: Int -> Int = 1 // trailing\n  // Next\n  /// Second\n  fn two x: Int -> Int = 2\n}}\n"
            );
            let expected = input.replace("// trailing\n", "// trailing\n\n");
            assert_safe_and_converged_fixture(&input, &expected);
        }
    }

    #[test]
    fn canonicalizes_implementation_member_boundaries() {
        let source = concat!(
            "struct Score { value: Int }\n",
            "\n",
            "impl Score { operator + self -> bonus: Int -> Score = Score { value: bonus }\n",
            "\n",
            "operator == self -> other: Score -> Bool = self.value == other.value }\n",
        );
        let expected = concat!(
            "struct Score { value: Int }\n",
            "\n",
            "impl Score {\n",
            "  operator + self -> bonus: Int -> Score = Score { value: bonus }\n",
            "\n",
            "  operator == self -> other: Score -> Bool = self.value == other.value\n",
            "}\n",
        );

        let first = format(source);
        assert_eq!(first.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn preserves_bodyless_declaration_boundaries_and_converges() {
        let input = include_str!("../tests/fixtures/declaration-boundaries.input.ssrg");
        let expected = include_str!("../tests/fixtures/declaration-boundaries.expected.ssrg");

        let first = format(input);
        assert!(first.changed);
        assert_eq!(first.text, expected);

        let tokens = lex("formatted.ssrg", &first.text);
        let cst = parse_cst_from_tokens(tokens);
        assert!(cst.errors.is_empty(), "{:#?}", cst.errors);
        assert!(cst.missing.is_empty(), "{:#?}", cst.missing);

        let second = format(expected);
        assert!(!second.changed, "{}", second.text);
        assert_eq!(second.text, expected);
    }

    #[test]
    fn preserves_top_level_boundaries_after_inline_trait_members() {
        assert_safe_and_converged_fixture(
            include_str!("../tests/fixtures/inline-trait-instance.input.ssrg"),
            include_str!("../tests/fixtures/inline-trait-instance.expected.ssrg"),
        );
    }

    #[test]
    fn canonicalizes_logical_operator_spacing() {
        let first = format("pub let result=True&&False||True\n");
        assert_eq!(first.text, "pub let result = True && False || True\n");

        let second = format(&first.text);
        assert!(!second.changed);
        assert_eq!(second.text, first.text);
    }

    #[test]
    fn canonicalizes_phase_one_layout_and_is_idempotent() {
        let source = concat!(
            "pub type Hand =   \r\n",
            "\t\t| Rock  \r\n",
            "      | Paper\r\n",
            "\r\n",
            "fn decide first: Hand -> second: Hand -> Hand =   \r\n",
            "      match (first, second) {\r\n",
            "          (Rock, Paper) -> Paper   \r\n",
            "            _ -> first\r\n",
            "      }\r\n",
            "\r\n",
            "\r\n",
        );
        let expected = concat!(
            "pub type Hand =\n",
            "  | Rock\n",
            "  | Paper\n",
            "\n",
            "fn decide first: Hand -> second: Hand -> Hand = match (first, second) {\n",
            "  (Rock, Paper) -> Paper\n",
            "  _ -> first\n",
            "}\n",
        );

        let first = format(source);
        assert!(first.changed);
        assert_eq!(first.text, expected);
        let second = format(&first.text);
        assert!(!second.changed);
        assert_eq!(second.text, expected);
    }

    #[test]
    fn preserves_recovery_source_byte_for_byte() {
        let source = "pub let answer: Int =   \r\n";
        let formatted = format(source);

        assert!(!formatted.changed, "{}", formatted.text);
        assert_eq!(formatted.text, source);
    }

    #[test]
    fn phase_one_goal_program_is_already_canonical() {
        let source = include_str!(
            "../../../examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg"
        );
        let formatted = format(source);

        assert!(!formatted.changed, "{}", formatted.text);
        assert_eq!(formatted.text, source);
    }

    #[test]
    fn compacts_short_do_items_without_losing_block_rhythm() {
        let source = concat!(
            "pub effect fn main =\n",
            "  do {\n",
            "    input <-\n",
            "      readLine ()\n",
            "      |> mapError StdinFailure\n",
            "    let parsed =\n",
            "      input\n",
            "      |> parseInput\n",
            "    parsed\n",
            "    |> println\n",
            "  }\n",
        );

        let expected = concat!(
            "pub effect fn main = do {\n",
            "  input <- readLine () |> mapError StdinFailure\n",
            "  let parsed = input |> parseInput\n",
            "  parsed |> println\n",
            "}\n",
        );
        let formatted = format(source);

        assert!(formatted.changed);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn compacts_an_operator_chain_that_fits_the_width() {
        let source = concat!(
            "fn transform value: Maybe<Int> -> Maybe<Int> =\n",
            "  increment <$> value\n",
            "  >>= validate\n",
        );

        let expected =
            "fn transform value: Maybe<Int> -> Maybe<Int> = increment <$> value >>= validate\n";
        let formatted = format(source);

        assert!(formatted.changed);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn indents_nested_match_arms_past_a_wrapped_match_header() {
        let source = concat!(
            "fn scan cell: Cell -> stone: Int -> Int = match cell {\n",
            "  Empty -> 0\n",
            "  Placed s -> match same s stone && same stone 1 && same s 2 {\n",
            "    True -> 1\n",
            "    False -> 2\n",
            "  }\n",
            "}\n",
        );
        let expected = concat!(
            "fn scan cell: Cell -> stone: Int -> Int =\n",
            "  match cell {\n",
            "    Empty -> 0\n",
            "    Placed s ->\n",
            "      match same s stone\n",
            "        && same stone 1\n",
            "        && same s 2 {\n",
            "        True -> 1\n",
            "        False -> 2\n",
            "      }\n",
            "  }\n",
        );

        let formatted = format_with_width(source, 48);
        assert_eq!(formatted.text, expected);
        assert!(!format_with_width(expected, 48).changed);
    }

    #[test]
    fn indents_match_arms_past_a_match_that_follows_a_comment() {
        let source = concat!(
            "fn describe number: Int -> String =\n",
            "  if number == 0 then \"zero\" else\n",
            "  // Split by sign and parity.\n",
            "  match (number > 0, number % 2) {\n",
            "  (True, 0) -> \"positive even\"\n",
            "  _ -> \"other\"\n",
            "}\n",
        );
        let expected = concat!(
            "fn describe number: Int -> String = if number == 0 then \"zero\" else\n",
            "  // Split by sign and parity.\n",
            "  match (number > 0, number % 2) {\n",
            "    (True, 0) -> \"positive even\"\n",
            "    _ -> \"other\"\n",
            "  }\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn keeps_an_enclosing_closer_at_its_level_after_a_wrapped_member_body() {
        let source = concat!(
            "instance Renamed<Local> {\n",
            "  fn paint<A> prefix: String -> owner: Local -> value: A -> (String -> String) ",
            "where Show<A>, Debug<A> = {\n",
            "    let text = show value\n",
            "    \\suffix: String -> prefix + text + suffix\n",
            "  }\n",
            "}\n",
            "\n",
            "let after = 1\n",
        );
        let expected = concat!(
            "instance Renamed<Local> {\n",
            "  fn paint<A> prefix: String -> owner: Local -> value: A -> (String -> String)\n",
            "  where Show<A>, Debug<A> = {\n",
            "    let text = show value\n",
            "    \\suffix: String -> prefix + text + suffix\n",
            "  }\n",
            "}\n",
            "\n",
            "let after = 1\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn indents_a_wrapped_lambda_body_past_its_match() {
        let source = concat!(
            "fn segments spots: Array<Int> -> Array<Int> = {\n",
            "  let build = \\index: Int -> match arrays.get index spots {\n",
            "    Just spot -> [spot]\n",
            "    Nothing -> []\n",
            "  }\n",
            "  build 0\n",
            "}\n",
        );
        let expected = concat!(
            "fn segments spots: Array<Int> -> Array<Int> = {\n",
            "  let build = \\index: Int ->\n",
            "    match arrays.get index spots {\n",
            "      Just spot -> [spot]\n",
            "      Nothing -> []\n",
            "    }\n",
            "  build 0\n",
            "}\n",
        );

        let formatted = format_with_width(source, 48);
        assert_eq!(formatted.text, expected);
        assert!(!format_with_width(expected, 48).changed);
    }

    #[test]
    fn keeps_block_items_apart_around_a_local_where_clause() {
        let source = concat!(
            "fn probe -> Int = {\n",
            "  fn sum n: Int -> Int = n\n",
            "  fn pair<A, B> left: A -> right: B -> Int where Read<A>, Read<B> = read left\n",
            "  sum 1\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, source);
        assert!(!formatted.changed);
    }

    #[test]
    fn keeps_a_trait_member_with_where_constraints_on_its_line() {
        let source = concat!(
            "trait Pair<T> {\n",
            "  fn both<A, B> tag: T -> left: A -> right: B -> String where Show<A>, Show<B>\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, source);
        assert!(!formatted.changed);
    }

    #[test]
    fn does_not_break_an_inline_match_arm_inside_its_body() {
        let source = concat!(
            "fn power result: Either<big.BigIntPowerError, big.BigInt> -> String = ",
            "match result { Left (big.NegativeBigIntExponent exponent) -> ",
            "\"negative:\" + ints.format exponent; Right result -> big.format result }\n",
        );
        let expected = concat!(
            "fn power result: Either<big.BigIntPowerError, big.BigInt> -> String =\n",
            "  match result { Left (big.NegativeBigIntExponent exponent) -> ",
            "\"negative:\" + ints.format exponent;\n",
            "    Right result -> big.format result }\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn lays_out_a_one_line_instance_member_like_its_own_line() {
        let source = concat!(
            "instance Functor<Box> { fn map<A, B> callback: (A -> B) -> value: Box<A> -> Box<B> = ",
            "match value { Empty -> Empty; Box item -> Box (callback item) } }\n",
        );
        let expected = concat!(
            "instance Functor<Box> {\n",
            "  fn map<A, B> callback: (A -> B) -> value: Box<A> -> Box<B> =\n",
            "    match value { Empty -> Empty; Box item -> Box (callback item) }\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn keeps_a_one_line_instance_header_with_a_tuple_argument_together() {
        let source = concat!(
            "instance Iterable<Rows, (Key, String)> { fn iterate input: Rows -> ",
            "iterator.Iterator<(Key, String)> = match input { Rows values -> iterator.unfold step 0 } }\n",
        );
        let expected = concat!(
            "instance Iterable<Rows, (Key, String)> {\n",
            "  fn iterate input: Rows -> iterator.Iterator<(Key, String)> =\n",
            "    match input { Rows values -> iterator.unfold step 0 }\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn joins_type_arguments_across_lines_next_to_comments() {
        let expected = "fn f u: Unit -> Int = {\n  // first\n  let a = make<{}, Never, Unit> ()\n  // second\n  a\n}\n";
        for source in [
            expected,
            "fn f u: Unit -> Int = {\n  // first\n  let a = make<{},\n    Never,\n    Unit> ()\n  // second\n  a\n}\n",
            "fn f u: Unit -> Int = {\n  // first\n  let a = make<\n    {}, Never, Unit\n  > ()\n  // second\n  a\n}\n",
        ] {
            let formatted = format_with_width(source, 88);
            assert_eq!(formatted.text, expected, "{source}");
        }
    }

    #[test]
    fn does_not_break_between_closing_type_argument_angles() {
        let source = concat!(
            "pub let marker: Marker<Array<String>> = ",
            "Marker<Array<String>> { label: \"ready\", value: [] }\n",
        );
        let expected = concat!(
            "pub let marker: Marker<Array<String>> = Marker<Array<String>> {\n",
            "  label: \"ready\",\n",
            "  value: []\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn does_not_break_a_conditional_inside_an_inline_match_arm() {
        let source = concat!(
            "pub fn advance state: State -> Maybe<(String, State)> = match state { ",
            "State n -> if n >= 2 then Nothing else Just (\"cell:\" + show n, State (n + 1)) }\n",
        );
        let expected = concat!(
            "pub fn advance state: State -> Maybe<(String, State)> =\n",
            "  match state { State n -> if n >= 2 then Nothing else ",
            "Just (\"cell:\" + show n, State (n + 1)) }\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn lays_out_a_line_broken_after_a_do_item_semicolon_like_a_later_run() {
        let source = concat!(
            "pub effect fn main = do {\n",
            "  fromEither bad |> effects.recover (\\message: String -> ",
            "do { say message; effects.succeed 0 })\n",
            "  effects.succeed ()\n",
            "}\n",
        );
        let expected = concat!(
            "pub effect fn main = do {\n",
            "  fromEither bad |> effects.recover (\\message: String -> do {\n",
            "    say message;\n",
            "    effects.succeed 0\n",
            "  })\n",
            "  effects.succeed ()\n",
            "}\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn keeps_a_logical_chain_that_fits_its_line_after_the_break() {
        let source = concat!(
            "fn inBounds r: Int -> c: Int -> Bool = r >= 0 && r < 8 && c >= 0 && c < 8\n",
            "\n",
            "fn isEdge r: Int -> c: Int -> Bool = r == 0 || r == 7 || c == 0 || c == 7\n",
            "\n",
            "pub effect fn main = do {\n",
            "  if inBounds 1 2 && isEdge 3 4 then println \"edge\" else println \"inner\"\n",
            "}\n",
        );
        let expected = concat!(
            "fn inBounds r: Int -> c: Int -> Bool =\n",
            "  r >= 0 && r < 8 && c >= 0 && c < 8\n",
            "\n",
            "fn isEdge r: Int -> c: Int -> Bool =\n",
            "  r == 0 || r == 7 || c == 0 || c == 7\n",
            "\n",
            "pub effect fn main = do {\n",
            "  if inBounds 1 2 && isEdge 3 4 then\n",
            "    println \"edge\"\n",
            "  else\n",
            "    println \"inner\"\n",
            "}\n",
        );

        let formatted = format_with_width(source, 48);
        assert_eq!(formatted.text, expected);
        assert!(!format_with_width(expected, 48).changed);
    }

    #[test]
    fn breaks_before_every_logical_operator_when_the_chain_does_not_fit() {
        let source = concat!(
            "fn inside row: Int -> col: Int -> Bool = ",
            "row >= 0 && row < size && col >= 0 && col < size\n",
        );
        let expected = concat!(
            "fn inside row: Int -> col: Int -> Bool =\n",
            "  row >= 0\n",
            "  && row < size\n",
            "  && col >= 0\n",
            "  && col < size\n",
        );

        let formatted = format_with_width(source, 44);
        assert_eq!(formatted.text, expected);
        assert!(!format_with_width(expected, 44).changed);
    }

    #[test]
    fn keeps_one_pipeline_step_per_line_after_the_break() {
        let source = "let total = values |> map price |> filter positive |> sum\n";
        let expected = concat!(
            "let total =\n",
            "  values\n",
            "  |> map price\n",
            "  |> filter positive\n",
            "  |> sum\n",
        );

        let formatted = format_with_width(source, 50);
        assert_eq!(formatted.text, expected);
        assert!(!format_with_width(expected, 50).changed);
    }

    #[test]
    fn wraps_a_long_pipeline_at_operator_boundaries() {
        let source = concat!(
            "pub effect fn main = do {\n",
            "  values |> map firstLongTransformation |> filter secondLongPredicate |> collect thirdLongValue |> println\n",
            "}\n",
        );
        let expected = concat!(
            "pub effect fn main = do {\n",
            "  values\n",
            "    |> map firstLongTransformation\n",
            "    |> filter secondLongPredicate\n",
            "    |> collect thirdLongValue\n",
            "    |> println\n",
            "}\n",
        );

        let first = format(source);
        assert_eq!(first.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn keeps_a_short_parenthesized_argument_compact_in_a_long_application() {
        let source = concat!(
            "let view = render firstLongArgument secondLongArgument thirdLongArgument ",
            "(dispatch state Submitted) fourthLongArgument fifthLongArgument\n",
        );

        let expected = concat!(
            "let view =\n",
            "  render firstLongArgument secondLongArgument thirdLongArgument ",
            "(dispatch state Submitted) fourthLongArgument fifthLongArgument\n",
        );

        let formatted = format(source);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn compacts_a_small_collection_and_preserves_declaration_spacing() {
        let source = concat!(
            "fn cx classes: Array<String> -> String =\n",
            "  join \" \" classes\n",
            "\n",
            "let cardClass =\n",
            "  cx [\n",
            "  \"rounded-2xl\",\n",
            "  \"bg-white\",\n",
            "  \"p-6\",\n",
            "  \"shadow-lg\"\n",
            "  ]\n",
        );

        let expected = concat!(
            "fn cx classes: Array<String> -> String = join \" \" classes\n",
            "\n",
            "let cardClass = cx [\"rounded-2xl\", \"bg-white\", \"p-6\", \"shadow-lg\"]\n",
        );
        let formatted = format(source);

        assert!(formatted.changed);
        assert_eq!(formatted.text, expected);
        assert!(!format(expected).changed);
    }

    #[test]
    fn preserves_pattern_bindings_inside_struct_block_and_nested_do_braces() {
        let source = concat!(
            "struct User {\n",
            "  id: Int,\n",
            "  name: String,\n",
            "}\n",
            "\n",
            "fn identifier -> Int = {\n",
            "  let { value } = { value: 1 }\n",
            "  let User { id, name } = User { id: value, name: \"Aki\" }\n",
            "  id\n",
            "}\n",
            "\n",
            "pub effect fn main =\n",
            "  do {\n",
            "    let (left, right) = (1, 2)\n",
            "    for (value, label) <- [(left + right, \"sum\")] {\n",
            "      println $ `${label}: ${value}`\n",
            "    }\n",
            "    println \"done\"\n",
            "  }\n",
        );

        let expected = concat!(
            "struct User { id: Int, name: String, }\n",
            "\n",
            "fn identifier -> Int = {\n",
            "  let { value } = { value: 1 }\n",
            "  let User { id, name } = User { id: value, name: \"Aki\" }\n",
            "  id\n",
            "}\n",
            "\n",
            "pub effect fn main = do {\n",
            "  let (left, right) = (1, 2)\n",
            "  for (value, label) <- [(left + right, \"sum\")] {\n",
            "    println $ `${label}: ${value}`\n",
            "  }\n",
            "  println \"done\"\n",
            "}\n",
        );

        let formatted = format(source);

        assert!(formatted.changed, "{}", formatted.text);
        assert_eq!(formatted.text, expected);
        assert!(!format(&expected).changed);
    }

    #[test]
    fn packs_callable_signatures_to_line_width_consistently() {
        let source = concat!(
            "fn inBounds r: Int -> c: Int -> Bool = r >= 0 && r < 8 && c >= 0 && c < 8\n",
            "\n",
            "fn toIndex r: Int -> c: Int -> Int = r * 8 + c\n",
            "\n",
            "fn initialCell r: Int -> c: Int -> Cell = Empty\n",
            "\n",
            "fn range start: Int -> limit: Int -> Array<Int> = if start >= limit then [] else [start]\n",
            "\n",
            "fn containsInt values: Array<Int> -> target: Int -> Bool = arrays.any (\\x -> x == target) values\n",
            "\n",
            "fn cellAt board: Array<Cell> -> r: Int -> c: Int -> Cell = board[toIndex r c]\n",
        );
        let expected_narrow = concat!(
            "fn inBounds r: Int -> c: Int -> Bool =\n",
            "  r >= 0 && r < 8 && c >= 0 && c < 8\n",
            "\n",
            "fn toIndex r: Int -> c: Int -> Int = r * 8 + c\n",
            "\n",
            "fn initialCell r: Int -> c: Int -> Cell = Empty\n",
            "\n",
            "fn range start: Int -> limit: Int\n",
            "  -> Array<Int> =\n",
            "  if start >= limit then [] else [start]\n",
            "\n",
            "fn containsInt values: Array<Int> -> target: Int\n",
            "  -> Bool =\n",
            "  arrays.any (\\x -> x == target) values\n",
            "\n",
            "fn cellAt board: Array<Cell> -> r: Int -> c: Int\n",
            "  -> Cell =\n",
            "  board[toIndex r c]\n",
        );

        let narrow = format_with_width(source, 48);
        assert_eq!(narrow.text, expected_narrow);
        assert!(!format_with_width(&narrow.text, 48).changed);

        let wide = format(source);
        assert!(wide.text.contains(
            "fn range start: Int -> limit: Int -> Array<Int> = if start >= limit then [] else [start]\n"
        ));
        assert!(wide
            .text
            .contains("fn containsInt values: Array<Int> -> target: Int -> Bool =\n"));
        assert!(wide.text.contains(
            "fn cellAt board: Array<Cell> -> r: Int -> c: Int -> Cell = board[toIndex r c]\n"
        ));
        assert!(!format(&wide.text).changed);
    }

    #[test]
    fn packs_bodyless_trait_and_foreign_signatures_to_line_width() {
        let source = concat!(
            "trait Render<A> {\n",
            "  fn render value: A -> String\n",
            "  fn renderDetailed value: A -> prefix: String -> suffix: String -> String\n",
            "}\n",
            "\n",
            "foreign \"typescript\" from \"host\" {\n",
            "  pure fn formatCell board: Array<Cell> -> row: Int -> col: Int -> String\n",
            "  task fn loadBoard endpoint: String -> timeout: Int -> retries: Int -> String\n",
            "}\n",
        );
        let expected_narrow = concat!(
            "trait Render<A> {\n",
            "  fn render value: A -> String\n",
            "  fn renderDetailed value: A -> prefix: String\n",
            "    -> suffix: String -> String\n",
            "}\n",
            "\n",
            "foreign \"typescript\" from \"host\" {\n",
            "  pure fn formatCell board: Array<Cell>\n",
            "    -> row: Int -> col: Int -> String\n",
            "  task fn loadBoard endpoint: String\n",
            "    -> timeout: Int -> retries: Int -> String\n",
            "}\n",
        );

        let narrow = format_with_width(source, 48);
        assert_eq!(narrow.text, expected_narrow);
        assert!(!format_with_width(&narrow.text, 48).changed);
    }

    #[test]
    fn lays_out_a_line_with_a_trailing_comment_like_the_line_without_it() {
        let source = concat!(
            "effect fn say text: String -> Unit with Console = ",
            "println text |> effects.recover ignore    // a comment past the line width\n",
            "\n",
            "fn decode text: String -> Either<json.DecodeError, Int> =\n",
            "  json.decodeString text  // decode\n",
            "\n",
            "instance Show<Box> {\n",
            "  fn show value: Box -> String =\n",
            "    match value { Box item -> item } // body\n",
            "} // end\n",
            "\n",
            "pub effect fn main -> Unit with Console fails String =\n",
            "  effects.scoped $\n",
            "    do { // scope\n",
            "      effects.succeed ()\n",
            "    }\n",
        );
        let expected = concat!(
            "effect fn say text: String -> Unit with Console = ",
            "println text |> effects.recover ignore // a comment past the line width\n",
            "\n",
            "fn decode text: String -> Either<json.DecodeError, Int> = ",
            "json.decodeString text // decode\n",
            "\n",
            "instance Show<Box> {\n",
            "  fn show value: Box -> String = match value { Box item -> item } // body\n",
            "} // end\n",
            "\n",
            "pub effect fn main -> Unit with Console fails String = effects.scoped $ do { // scope\n",
            "  effects.succeed ()\n",
            "}\n",
        );
        assert_safe_and_converged_fixture(source, expected);
    }

    #[test]
    fn keeps_items_on_their_lines_in_a_group_with_a_comment() {
        let source = concat!(
            "struct User {\n",
            "  id: Int,\n",
            "  name: String // shown to others\n",
            "}\n",
            "\n",
            "let sizes = [\n",
            "  1, // small\n",
            "  2,\n",
            "  3\n",
            "]\n",
            "\n",
            "let squares = [ // up to three\n",
            "  x * x\n",
            "  | x <- sizes\n",
            "]\n",
        );
        let expected = source.replace("  x * x\n  | x", "  x * x | x");
        assert_safe_and_converged_fixture(source, &expected);
    }

    #[test]
    fn indents_a_line_that_continues_a_do_item_after_a_comment() {
        let source = concat!(
            "pub effect fn main -> Unit = do {\n",
            "  first <- server.listen { hostname: \"127.0.0.1\", port: 1, path: \"/socket\", ",
            "handler: handle done } // first\n",
            "    |> effects.mapError errorMessage\n",
            "  let select: String -> Either<String, Int> = choose<Int>\n",
            "  println (select \"a\")\n",
            "}\n",
        );
        let expected = concat!(
            "pub effect fn main -> Unit = do {\n",
            "  first <- server.listen {\n",
            "    hostname: \"127.0.0.1\",\n",
            "    port: 1,\n",
            "    path: \"/socket\",\n",
            "    handler: handle done\n",
            "  } // first\n",
            "    |> effects.mapError errorMessage\n",
            "  let select: String -> Either<String, Int> = choose<Int>\n",
            "  println (select \"a\")\n",
            "}\n",
        );
        assert_safe_and_converged_fixture(source, expected);
    }

    #[test]
    fn canonicalizes_alias_layout_without_changing_its_type_structure() {
        let source = concat!(
            "pub alias Pair<A> = { left: A, right: A }  \r\n",
            "\r\n",
            "alias TaskResult<A> =\r\n",
            "      Effect<{}, Never, A>\r\n",
            "alias StateT<S, M<_>, A> = S -> M<(A, S)>\r\n",
        );
        let expected = concat!(
            "pub alias Pair<A> = { left: A, right: A }\n",
            "\n",
            "alias TaskResult<A> = Effect<{}, Never, A>\n\n",
            "alias StateT<S, M<_>, A> = S -> M<(A, S)>\n",
        );

        let first = format(source);
        assert!(first.changed);
        assert_eq!(first.text, expected);
        assert!(!format(&first.text).changed);
    }
}
