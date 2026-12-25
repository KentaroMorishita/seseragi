//! A record of one field without a type name breaks like any other record
//! (spec 12.8).

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format_source(source: &str) -> Option<String> {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    (cst.errors.is_empty() && cst.missing.is_empty()).then(|| format_cst(&tokens, &cst).text)
}

fn assert_format(source: &str, expected: &str) {
    let formatted = format_source(source).expect("source formats");
    assert_eq!(formatted, expected);
    assert_eq!(format_source(expected).expect("output formats"), expected);
}

const LONG: &str = "aVeryLongFieldNameThatTakesUpMostOfTheLineByItself";

#[test]
fn a_record_too_long_for_a_line_opens() {
    assert_format(
        &format!("let r = {{ {LONG}: \"and a long string value as well\" }}\n"),
        &format!("let r = {{\n  {LONG}: \"and a long string value as well\"\n}}\n"),
    );
    assert_format(
        &format!("let r = {{ first: {{ {LONG}: \"and a long string value a\" }} }}\n"),
        &format!("let r = {{\n  first: {{\n    {LONG}: \"and a long string value a\"\n  }}\n}}\n"),
    );
    assert_format(
        &format!("fn f p: {{ {LONG}?: Maybe<Either<String, Array<Int>>> }} -> Int = 1\n"),
        &format!("fn f p: {{\n  {LONG}?: Maybe<Either<String, Array<Int>>>\n}} -> Int =\n  1\n"),
    );
}

#[test]
fn a_record_that_fits_a_line_of_its_own_stays_closed() {
    let source = "effect fn reported<A> action: Effect<{ fileSystem: FileSystem }, String, A> -> String\nwith fileSystem: FileSystem =\n  run action\n";
    assert_format(source, source);
    let source = "println (render (items { children: [item { children: \"one\" }, item { children: \"two\" }] }))";
    let source = format!("pub effect fn main -> Unit with Console = do {{\n  {source}\n}}\n");
    assert_format(&source, &source);
}

#[test]
fn line_breaks_in_the_source_do_not_open_a_record() {
    assert_format("let r = {\n  a: 1\n}\n", "let r = { a: 1 }\n");
    assert_format(
        "let r = f { a: 1, b: {\n      c: 2\n    }\n}\n",
        "let r = f { a: 1, b: { c: 2 } }\n",
    );
}

#[test]
fn a_block_is_no_record() {
    let source = "let r = {\n  let a: Int = 1\n  a\n}\n";
    assert_format(source, source);
}

#[test]
fn no_line_breaks_inside_a_value_that_fits_a_line() {
    let places = [
        "let r = @\n",
        "fn f v: Int -> R = @\n",
        "let g = \\v -> @\n",
        "let r = make @\n",
        "let r = f (@)\n",
        "let r = f (\\v -> @)\n",
        "fn f v: T -> R =\n  match v {\n    A -> @\n    B -> 1\n  }\n",
        "let r = { first: @ }\n",
        "effect fn m a: Int -> Unit = do {\n  let r = @\n  pure @\n}\n",
    ];
    for place in places {
        for words in 10..26 {
            let field = format!("x: f{}", " ab".repeat(words));
            let closed = place.replace('@', &format!("{{ {field} }}"));
            let open = place.replace('@', &format!("{{\n{field}\n}}"));
            let formatted = format_source(&closed).expect("source formats");
            assert!(formatted.contains(&field), "{formatted}");
            assert_format(&open, &formatted);
        }
    }
}

#[test]
fn a_record_around_statements_or_arms_keeps_its_lines() {
    for source in [
        "let r = {\n  a: match v {\n      A -> 1\n      B -> 2\n    }\n}\n",
        "let r = {\n  a: do {\n      x <- y\n      pure x\n    }\n}\n",
        "let r = {\n  a: \\v -> {\n    let b = 1\n    b\n  }\n}\n",
        "let r = do {\n  x: xs\n}\n",
    ] {
        assert_format(source, source);
    }
}
