//! Brackets around one item that takes several lines stay on the lines of the
//! item, unless the item also breaks outside its block (spec 12.8).

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format_source(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    assert!(
        cst.errors.is_empty() && cst.missing.is_empty(),
        "invalid source:\n{source}"
    );
    format_cst(&tokens, &cst).text
}

/// Every source formats to `expected`, which stays as it is.
fn assert_format(sources: &[&str], expected: &str) {
    for source in sources.iter().chain([&expected]) {
        assert_eq!(format_source(source), expected, "from:\n{source}");
    }
}

#[test]
fn brackets_stay_with_the_block_they_are_around() {
    for rest in ["", " 4", " (g 1)"] {
        assert_format(
            &[
                &format!("let x = f (do {{\n  a <- b\n  c\n}}\n){rest}\n"),
                &format!("let x = f (\n  do {{\n    a <- b\n    c\n  }}\n){rest}\n"),
            ],
            &format!("let x = f (do {{\n  a <- b\n  c\n}}){rest}\n"),
        );
    }
    assert_format(
        &["let x = f (\n  \\v -> match v {\n    1 -> 2\n    _ -> 3\n  }\n)\n"],
        "let x = f (\\v -> match v {\n  1 -> 2\n  _ -> 3\n})\n",
    );
    assert_format(
        &["let x = f ([\n    do {\n      a <- b\n      c\n    },\n    2\n  ]\n)\n"],
        "let x = f ([\n  do {\n    a <- b\n    c\n  },\n  2\n])\n",
    );
}

#[test]
fn a_short_rest_after_the_block_stays_on_its_line() {
    assert_format(
        &["let x = f (do {\n    a <- b\n    c\n  } |> g)\n"],
        "let x = f (do {\n  a <- b\n  c\n} |> g)\n",
    );
}

#[test]
fn an_item_that_breaks_outside_its_block_takes_lines_of_its_own() {
    let first = "|> longFunctionName firstArgument secondArgument";
    let second = "|> anotherFunctionName firstArgument secondArgument";
    assert_format(
        &[&format!(
            "let x = f (do {{\n  a <- b\n  c\n}} {first} {second})\n"
        )],
        &format!("let x = f (\n  do {{\n    a <- b\n    c\n  }}\n    {first}\n    {second}\n)\n"),
    );
}

#[test]
fn a_comment_keeps_the_lines_of_its_group() {
    let source = "let x = f (\n  // why\n  do {\n    a <- b\n    c\n  }\n)\n";
    assert_eq!(format_source(source), source);
}
