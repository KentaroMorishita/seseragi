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
