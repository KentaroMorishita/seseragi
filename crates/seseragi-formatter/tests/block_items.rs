//! A group whose item holds a block on several lines cannot fit a line, so it
//! puts every item on a line of its own (spec 12.8).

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
fn items_around_a_block_take_a_line_each() {
    assert_format(
        &[
            "let xs = [\\x -> do {\n  a <- b\n  c\n}, g 2]\n",
            "let xs = [\n  \\x -> do {\n    a <- b\n    c\n  }, g 2]\n",
        ],
        "let xs = [\n  \\x -> do {\n    a <- b\n    c\n  },\n  g 2\n]\n",
    );
    assert_format(
        &["let xs = (f, match y {\n  A -> 1\n  B -> 2\n})\n"],
        "let xs = (\n  f,\n  match y {\n    A -> 1\n    B -> 2\n  }\n)\n",
    );
    assert_format(
        &["let xs = `[1, match y {\n  A -> 1\n  B -> 2\n},]\n"],
        "let xs = `[\n  1,\n  match y {\n    A -> 1\n    B -> 2\n  },\n]\n",
    );
    assert_format(
        &[
            "let r = { b: 2, act: \\x -> do {\n  a <- b\n  c\n} }\n",
            "let r = {\n  b: 2, act:\n    \\x -> do {\n    a <- b\n    c\n  }\n}\n",
        ],
        "let r = {\n  b: 2,\n  act: \\x -> do {\n    a <- b\n    c\n  }\n}\n",
    );
}

#[test]
fn groups_around_an_opened_group_open_too() {
    assert_format(
        &["let xs = [1, [2, \\x -> do {\n  a <- b\n  c\n}]]\n"],
        "let xs = [\n  1,\n  [\n    2,\n    \\x -> do {\n      a <- b\n      c\n    }\n  ]\n]\n",
    );
}

#[test]
fn a_long_application_breaks_inside_its_item() {
    let label = "\"a label that is long enough to need a line of its own\"";
    assert_format(
        &[&format!(
            "let xs = [\\x -> do {{\n  a <- b\n  c\n}}, check {label}\n(equal first (second third))]\n"
        )],
        &format!(
            "let xs = [\n  \\x -> do {{\n    a <- b\n    c\n  }},\n  check {label}\n    (equal first (second third))\n]\n"
        ),
    );
}

#[test]
fn a_block_on_one_line_keeps_its_group_on_the_line() {
    assert_format(
        &["let xs = [do { a }, g\n 2]\n"],
        "let xs = [do { a }, g 2]\n",
    );
}

#[test]
fn closers_after_an_opened_group_settle_at_once() {
    let text = "\"a long text that fills the line up to the width limit of eighty-eight\"";
    assert_format(
        &[&format!(
            "let value = f ([\\v -> do {{ a <- b; {text} }}, 3])\n"
        )],
        &format!("let value = f ([\n  \\v -> do {{\n    a <- b;\n    {text}\n  }},\n  3\n])\n"),
    );
    assert_format(
        &[&format!(
            "let value = f (([1, 2], do {{ a <- b; {text} }}, 3))\n"
        )],
        &format!("let value = f ((\n  [1, 2],\n  do {{\n    a <- b;\n    {text}\n  }},\n  3\n))\n"),
    );
}

#[test]
fn opening_the_outer_group_may_keep_the_inner_block_on_its_line() {
    let apply = "apply (\\v -> longFunctionName firstArgument secondArgument)";
    assert_format(
        &[&format!(
            "let r = {{ gamma: {apply} (apply (f x) (g (h y))), alpha: (1, do {{ a <- b; x }}) }}\n"
        )],
        &format!(
            "let r = {{\n  gamma: {apply}\n    (apply (f x) (g (h y))),\n  alpha: (1, do {{ a <- b; x }})\n}}\n"
        ),
    );
}

// Splitting one long line opens both groups, though the first one fits once
// the second one is open.
#[test]
fn a_group_beside_an_opened_group_stays_on_its_line_when_it_fits() {
    let long = "aLongFunctionName x + aLongFunctionName x";
    assert_format(
        &[&format!(
            "fn f x: Int -> Int = {{ let a = (f (({{ a: 1, b: x }}, {{ let v = x; aLongFunctionName x }})) (((aLongFunctionName x, x), {{ let v = {long}; {long} }}))); x }}\n"
        )],
        &format!(
            "fn f x: Int -> Int = {{\n  let a = (f (({{ a: 1, b: x }}, {{ let v = x; aLongFunctionName x }})) ((\n    (aLongFunctionName x, x),\n    {{\n      let v = {long};\n      {long}\n    }}\n  ))); x\n}}\n"
        ),
    );
}
