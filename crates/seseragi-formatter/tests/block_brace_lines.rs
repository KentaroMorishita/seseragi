//! A statement block on several lines has its braces on lines of their own,
//! wherever the source broke the line.

use seseragi_formatter::{format_cst_with_options, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    assert!(cst.errors.is_empty(), "{source}");
    format_cst_with_options(&tokens, &cst, FormatOptions::new(88)).text
}

#[track_caller]
fn assert_formats(sources: &[&str], expected: &str) {
    for source in sources.iter().chain([&expected]) {
        assert_eq!(format(source), expected, "{source}");
    }
}

#[test]
fn every_line_break_gives_the_same_block() {
    assert_formats(
        &[
            "fn a x: Int -> Int = {\n  let r = x\n  r }\n",
            "fn a x: Int -> Int = { let r = x\n  r }\n",
            "fn a x: Int -> Int = { let r = x\n  r\n}\n",
        ],
        "fn a x: Int -> Int = {\n  let r = x\n  r\n}\n",
    );
    assert_formats(
        &["effect fn main = do { println \"a\"\n  println \"b\" }\n"],
        "effect fn main = do {\n  println \"a\"\n  println \"b\"\n}\n",
    );
}

#[test]
fn a_last_conditional_or_match_does_not_hold_the_brace() {
    assert_formats(
        &["fn a x: Int -> Int = {\n  let r = x\n  if r == 1 then\n    2\n  else\n    3 }\n"],
        "fn a x: Int -> Int = {\n  let r = x\n  if r == 1 then 2 else 3\n}\n",
    );
    assert_formats(
        &["fn a x: Int -> Int = {\n  let r = x\n  match r { 1 -> 2; _ -> 3 } }\n"],
        "fn a x: Int -> Int = {\n  let r = x\n  match r { 1 -> 2; _ -> 3 }\n}\n",
    );
}

#[test]
fn an_argument_keeps_the_rest_of_the_call_after_the_brace() {
    assert_formats(
        &["let a = f (\\x -> { let r = x\n  r }) |> abs\n"],
        "let a = f (\\x -> {\n  let r = x\n  r\n}) |> abs\n",
    );
}

#[test]
fn a_block_on_one_line_stays_there() {
    for source in [
        "fn a x: Int -> Int = { let r = x; r }\n",
        "let a = f (\\x -> { let r = x; r }) |> abs\n",
    ] {
        assert_eq!(format(source), source);
    }
}

#[test]
fn a_comment_after_the_opening_brace_stays_there() {
    assert_formats(
        &["fn a x: Int -> Int = { // first\n  let r = x\n  r }\n"],
        "fn a x: Int -> Int = { // first\n  let r = x\n  r\n}\n",
    );
}

#[test]
fn a_block_with_only_a_result_follows_the_same_rule() {
    assert_formats(
        &[
            "fn h x: Int -> Int = {\n  x }\n",
            "fn h x: Int -> Int = { x\n}\n",
        ],
        "fn h x: Int -> Int = {\n  x\n}\n",
    );
    assert_formats(
        &["effect fn main = do { println \"a\"\n}\n"],
        "effect fn main = do {\n  println \"a\"\n}\n",
    );
    assert_formats(
        &["fn k xs: Array<Int> -> Array<Int> = for x <- xs { x\n}\n"],
        "fn k xs: Array<Int> -> Array<Int> = for x <- xs {\n  x\n}\n",
    );
    for source in [
        "fn h x: Int -> Int = { x }\n",
        "effect fn main = do { println \"a\" }\n",
        "let a = { x: 1 }\n",
        "effect fn f xs: Array<Int> = for x <- xs { g { x, } }\n",
        "let a = { 1 } + 2\n",
    ] {
        assert_eq!(format(source), source);
    }
}

#[test]
fn a_result_on_several_lines_does_not_share_them_with_the_braces() {
    assert_formats(
        &[
            "effect fn f x: Int -> Unit = do { match x {\n  1 -> println \"a\"\n  _ -> println \"b\"\n} }\n",
            "effect fn f x: Int -> Unit = do { match x {\n  1 -> println \"a\"\n  _ -> println \"b\"\n}\n}\n",
        ],
        "effect fn f x: Int -> Unit = do {\n  match x {\n    1 -> println \"a\"\n    _ -> println \"b\"\n  }\n}\n",
    );
}

#[test]
fn a_loop_that_fits_after_the_equals_sign_stays_on_one_line() {
    let source = "pub effect fn main -> Unit with Console fails ConsoleError =\n  for line <- exercise () { println line }\n";
    assert_formats(&[], source);
}

#[test]
fn inline_match_arms_preserve_the_break_before_the_closing_brace() {
    for arms in ["_ -> 1", "1 -> 1; _ -> 2"] {
        for gap in [" ", "\n"] {
            let source = format!("let x = match 1 {{ {arms}{gap}}}\n");
            let formatted = format(&source);
            assert_eq!(formatted, source);
            assert_eq!(format(&formatted), formatted);
        }
    }
}

#[test]
fn a_match_body_and_a_rec_group_follow_the_same_rule() {
    assert_formats(
        &[
            "fn f m: Maybe<Int> -> Int = match m { Nothing -> 0\n  Just x -> x }\n",
            "fn f m: Maybe<Int> -> Int = match m {\n  Nothing -> 0\n  Just x -> x }\n",
            "fn f m: Maybe<Int> -> Int = match m { Nothing -> 0\n  Just x -> x\n}\n",
        ],
        "fn f m: Maybe<Int> -> Int = match m {\n  Nothing -> 0\n  Just x -> x\n}\n",
    );
    assert_formats(
        &[
            "rec { fn a n: Int -> Int = b n\n  fn b n: Int -> Int = a n }\n",
            "rec {\n  fn a n: Int -> Int = b n\n  fn b n: Int -> Int = a n }\n",
        ],
        "rec {\n  fn a n: Int -> Int = b n\n  fn b n: Int -> Int = a n\n}\n",
    );
    for source in [
        "fn f m: Maybe<Int> -> Int = match m { Nothing -> 0; Just x -> x }\n",
        "rec { fn a n: Int -> Int = b n; fn b n: Int -> Int = a n }\n",
        "fn f m: Maybe<Int> -> Int = match m { // first\n  Nothing -> 0\n  Just x -> x\n}\n",
    ] {
        assert_eq!(format(source), source);
    }
}

#[test]
fn a_member_after_the_opening_brace_keeps_its_body() {
    assert_formats(
        &["instance Eq<Value> { fn eq left: Value -> right: Value -> Bool =\n    match left { A a -> match right { A b -> a == b } }\n}\n"],
        "instance Eq<Value> {\n  fn eq left: Value -> right: Value -> Bool =\n    match left { A a -> match right { A b -> a == b } }\n}\n",
    );
    assert_formats(
        &["trait Foo<A> { fn foo a: A\n  -> Int }\n"],
        "trait Foo<A> {\n  fn foo a: A -> Int\n}\n",
    );
}

#[test]
fn wrapping_an_inner_block_also_breaks_its_enclosing_blocks() {
    assert_formats(
        &["fn f x: Int -> Int = { { { let value = aLongFunctionName x + anotherLongFunctionName x + x; value + value + value } } }\n"],
        "fn f x: Int -> Int = {\n  {\n    {\n      let value = aLongFunctionName x + anotherLongFunctionName x + x;\n      value + value + value\n    }\n  }\n}\n",
    );
    let second = "fn f x: Int -> Int = { first (second (third x)) + first (second (third x)) + (do { match x { 1 -> 1; _ -> 2 } }) }\n";
    let once = format(second);
    let twice = format(&once);
    assert_eq!(once, twice, "{once}");
    assert!(
        once.starts_with("fn f x: Int -> Int = {\n"),
        "expected outer block brace to break on first pass:\n{once}"
    );
    assert_eq!(
        format("fn f x: Int -> Int = { { { x } } }\n"),
        "fn f x: Int -> Int = { { { x } } }\n"
    );
    let mut failures = Vec::new();
    for source in [
        "fn f x: Int -> Int = { ([aLongFunctionName, \"some text here\"], { let v = x; (third x) }) }\n",
        "fn f x: Int -> Int = { { a: { let v = (for y <- xs { 1 }); [x, value] }, b: { { x } } } }\n",
        "fn f x: Int -> Int = { (match x { 1 -> (\\y: Int -> 1); _ -> (do { let w = value; x }) }) }\n",
    ] {
        let once = format(source);
        let twice = format(&once);
        if once != twice {
            failures.push(format!("input:\n{source}once:\n{once}twice:\n{twice}"));
        }
    }
    assert!(
        failures.is_empty(),
        "not idempotent:\n{}",
        failures.join("\n---\n")
    );
}

#[test]
fn the_items_of_a_block_come_apart_before_what_they_hold() {
    let long = "aLongFunctionName x + aLongFunctionName x + aLongFunctionName x";
    for item in [
        "({ let v = x; v }, [1, 2])",
        "f ({ let v = x; v }) 1",
        "(if x == 1 then ({ let v = x; v }, 1) else (x, 2))",
    ] {
        assert_formats(
            &[&format!(
                "fn f x: Int -> Int = {{ let a = {long}; {item} }}\n"
            )],
            &format!("fn f x: Int -> Int = {{\n  let a = {long};\n  {item}\n}}\n"),
        );
    }
}

#[test]
fn a_group_that_fits_in_an_opened_one_stays_on_a_line() {
    let long = "aLongFunctionName x + aLongFunctionName x + aLongFunctionName x";
    assert_formats(
        &[&format!(
            "fn f x: Int -> Int = {{ ([{{ let v = x; 1 }}, (1, 1)], {{ let v = {long}; {long} }}) }}\n"
        )],
        &format!(
            "fn f x: Int -> Int = {{\n  (\n    [{{ let v = x; 1 }}, (1, 1)],\n    {{\n      let v = {long};\n      {long}\n    }}\n  )\n}}\n"
        ),
    );
}

#[test]
fn a_single_expression_keeps_the_block_layout() {
    assert_formats(&[], "fn f x: Int -> Int = { x + 1 }\n");
    assert_formats(
        &[
            "fn f x: Int -> Int = {\n  x + 1 }\n",
            "fn f x: Int -> Int = { x + 1\n}\n",
        ],
        "fn f x: Int -> Int = {\n  x + 1\n}\n",
    );
    assert_formats(
        &["fn f x: Int -> Int = { x + 1 // result\n}\n"],
        "fn f x: Int -> Int = {\n  x + 1 // result\n}\n",
    );
    assert_formats(
        &["fn f x: Int -> Int = { x +\n1 }\n"],
        "fn f x: Int -> Int = { x + 1 }\n",
    );
    assert_formats(
        &["effect fn f x: Int -> Int = do { x +\n1 }\n"],
        "effect fn f x: Int -> Int = do { x + 1 }\n",
    );
    let expression = "x + ".repeat(16) + "1";
    assert_formats(
        &[&format!("fn f x: Int -> Int = {{ {expression} }}\n")],
        &format!("fn f x: Int -> Int =\n  {{ {expression} }}\n"),
    );
}

#[test]
fn a_line_break_inside_an_arm_of_a_match_on_one_line_means_nothing() {
    assert_formats(
        &[
            "let x = match 1 { n ->\n  n + 1 }\n",
            "let x = match 1 { n -> n +\n  1 }\n",
            "let x = match 1 { n -> n\n  + 1 }\n",
        ],
        "let x = match 1 { n -> n + 1 }\n",
    );
    assert_formats(
        &[
            "let x = match 1 { 1 ->\n  2; n -> n + 1 }\n",
            "let x = match 1 { 1 -> 2; n ->\n  n + 1 }\n",
        ],
        "let x = match 1 { 1 -> 2; n -> n + 1 }\n",
    );
    assert_formats(
        &["let x = match 1 { n -> match n { m ->\n  m } }\n"],
        "let x = match 1 { n -> match n { m -> m } }\n",
    );
}

#[test]
fn a_line_break_between_the_arms_of_a_match_or_after_a_comment_stays() {
    assert_formats(
        &["let x = match 1 { 1 -> 2\n  n -> n + 1 }\n"],
        "let x = match 1 {\n  1 -> 2\n  n -> n + 1\n}\n",
    );
    assert_formats(&[], "let x = match 1 { n -> // rest\n  n + 1 }\n");
    assert_formats(&[], "let x = match 1 { n ->\n  n + 1 // rest\n}\n");
}

#[test]
fn a_line_break_in_the_header_of_a_for_means_nothing() {
    for expected in [
        "let a = for x <- [1] { x }\n",
        "let a = for (x, y) <- pairs { x + y }\n",
        "let a = for x <- f y { g x }\n",
        "let a = for x <- (for y <- ys { y }) { x }\n",
        "let a = for x <- xs {\n  let y = x\n  y\n}\n",
        "effect fn main = do {\n  a <- first\n  for x <- a { x }\n  b <- second\n  succeed b\n}\n",
    ] {
        assert_formats(&[], expected);
        // The header runs from the first `for` to the brace of its body.
        let start = expected.find("for ").expect("a for");
        let end = expected.rfind(") {").map_or_else(
            || start + expected[start..].find(" {").expect("a body"),
            |close| close + 1,
        );
        for (gap, _) in expected[start..end].match_indices(' ') {
            for indent in ["", "  ", "      "] {
                let gap = start + gap;
                // A body may be on several lines, also that of an inner `for`.
                if expected[..gap].ends_with('{') || expected[gap + 1..].starts_with('}') {
                    continue;
                }
                let source = format!("{}\n{indent}{}", &expected[..gap], &expected[gap + 1..]);
                // A name at the start of a line begins an item of its own.
                if indent.is_empty() && !source[gap + 1..].starts_with("<-") {
                    continue;
                }
                assert_eq!(format(&source), expected, "{source}");
            }
        }
    }
}

#[test]
fn a_comment_in_the_header_of_a_for_keeps_its_line() {
    assert_formats(&[], "let a = for x // item\n  <- [1] { x }\n");
    assert_formats(&[], "let a = for // item\n  x <- [1] { x }\n");
}

#[test]
fn declarations_after_semicolons_join_only_their_own_header() {
    for header in ["let b: Int = 2", "fn f x: Int -> Int = x"] {
        for (position, _) in header.match_indices(' ') {
            let broken = format!("{}\n  {}", &header[..position], &header[position + 1..]);
            assert_formats(
                &[&format!("let a = 1; {broken}\nlet c = 3\n")],
                &format!("let a = 1; {header}\n\nlet c = 3\n"),
            );
            assert_formats(
                &[&format!("let out = {{ let a = 1; {broken}; a }}\n")],
                &format!("let out = {{\n  let a = 1; {header}; a\n}}\n"),
            );
        }
    }
}

#[test]
fn header_joins_preserve_comments_and_nested_statements() {
    assert_formats(
        &["let a = 1; let b\n= 2 // second\nlet c = 3\n"],
        "let a = 1; let b = 2 // second\n\nlet c = 3\n",
    );
    assert_formats(
        &["let out = {\n  let a = 1; let b\n  = 2 // second\n  b\n}\n"],
        "let out = {\n  let a = 1; let b = 2 // second\n  b\n}\n",
    );
    assert_formats(&[], "let out = { let a = 1; a }\n\nlet b = 2\n");
}
