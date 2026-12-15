//! The indent of lines that continue an item after a `//` comment.

use seseragi_formatter::{format_cst_with_options, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens};

const EXPECTED: &str = include_str!("fixtures/comment-continuations.expected.ssrg");

fn format_with_width(source: &str, width: usize) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    assert!(cst.errors.is_empty(), "{:?}\n{source}", cst.errors);
    assert!(cst.missing.is_empty(), "{:?}\n{source}", cst.missing);
    format_cst_with_options(&tokens, &cst, FormatOptions::new(width)).text
}

fn format(source: &str) -> String {
    format_with_width(source, 88)
}

#[test]
fn keeps_continuations_one_level_past_their_item() {
    assert_eq!(format(EXPECTED), EXPECTED);
}

#[test]
fn restores_the_indent_of_continuations() {
    let flat: String = EXPECTED
        .lines()
        .map(|line| format!("{}\n", line.trim_start()))
        .collect();
    assert_eq!(format(&flat), EXPECTED);
}

#[test]
fn moves_else_after_a_commented_branch_to_its_own_line() {
    let source = "fn pick a: Int -> Int = if a > 2 then // big\n1 else if a > 1 then // mid\n2 else // small\n3\n";
    assert_eq!(
        format(source),
        "fn pick a: Int -> Int = if a > 2 then // big\n    1\n  else if a > 1 then // mid\n    2\n  else // small\n    3\n"
    );
}

#[test]
fn keeps_else_on_the_line_of_an_uncommented_branch() {
    let source = "fn pick a: Int -> Int =\n  // Both branches return an Int.\n  if a > 2 then 1 else // small\n    2\n";
    assert_eq!(format(source), source);
}

#[test]
fn joins_the_arguments_after_a_comment() {
    let source = "let total = add // both\n  1\n  2\n";
    let expected = "let total = add // both\n  1 2\n";
    assert_eq!(format(source), expected);
    assert_eq!(format(expected), expected);
}

#[test]
fn aligns_a_wrapped_else_with_the_if_before_the_comment() {
    let source = "fn pick a: Int -> Int = {\n  if a > 1 // first\n    && a < 100 then firstResult a else otherResult a\n}\n";
    let expected = "fn pick a: Int -> Int = {\n  if a > 1 // first\n    && a < 100 then\n    firstResult a\n  else\n    otherResult a\n}\n";
    assert_eq!(format_with_width(source, 40), expected);
    assert_eq!(format_with_width(expected, 40), expected);
}

#[test]
fn indents_blocks_opened_on_a_continuation() {
    let source = "fn pick a: Int -> Int = {\n  add 1 // one\n    $ match a {\n      0 -> 1\n      _ -> 2\n    }\n}\n";
    assert_eq!(format(source), source);
}

#[test]
fn counts_the_added_indent_when_splitting_a_one_line_block() {
    // Every width around the line's own, so that the line fits without the
    // added indent but not with it.
    for source in [
        "let outer: Maybe<Int> // why\n  = do { first; second third }\n",
        "fn outer a: Int -> Int // why\n  = { let b = 1; second third }\n",
        "fn outer a: Int -> Int = {\n  first // why\n    $ do { first; second third }\n}\n",
    ] {
        for width in 20..48 {
            let first = format_with_width(source, width);
            let second = format_with_width(&first, width);
            assert_eq!(first, second, "width {width}");
            assert!(
                first.lines().all(|line| line.trim() != "="),
                "width {width}\n{first}"
            );
        }
    }
}
