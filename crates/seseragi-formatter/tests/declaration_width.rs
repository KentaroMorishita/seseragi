use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format(source: &str) -> Option<String> {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    (cst.errors.is_empty() && cst.missing.is_empty()).then(|| format_cst(&tokens, &cst).text)
}

/// Each expected text is also the result of formatting it on one line.
#[test]
fn long_declarations_break_between_their_items() {
    let cases = [
        (
            "type arguments stay together in a tuple",
            r#"fn tuple value: Int -> (
  Either<HandInputError, Hand>,
  Either<HandInputError, Hand>,
  Maybe<Hand>,
  Maybe<Hand>,
  Int
) =
  go value
"#,
        ),
        (
            "type arguments stay together in a record",
            r#"fn tuple value: Int -> {
  first: Either<HandInputError, Hand>,
  second: Either<HandInputError, Hand>,
  third: Maybe<Hand>
} =
  go value
"#,
        ),
        (
            "a type annotation that fits stays on its line",
            r#"pub let table: Array<{ name: String, value: Int }> = [
  { name: "a", value: 1 },
  { name: "b", value: 2 },
  { name: "c", value: 3 }
]
"#,
        ),
        (
            "a struct with deriving",
            r#"struct Envelope deriving JsonEncode, JsonDecode {
  first: Int,
  payload: { label: String },
  after: Bool,
  last: Int
}
"#,
        ),
        (
            "parameters without arrows",
            r#"effect fn finish firstParameter: Array<Int> secondParameter: Array<Int>
  thirdParameter: Array<Int> _value: Unit =
  effects.succeed 1
"#,
        ),
        (
            "the items of a with clause",
            r#"effect fn wide -> Unit
with Console, childProcesses: children.ChildProcesses, fileSystem: fs.FileSystem,
  process: process.Process =
  go ()
"#,
        ),
    ];
    for (name, expected) in cases {
        let line = expected.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(format(&line).as_deref(), Some(expected), "{name}");
        assert_eq!(format(expected).as_deref(), Some(expected), "{name} again");
    }
}

#[test]
fn top_level_let_headers_ignore_optional_breaks() {
    let array =
        r#"["formatter", "playground", "curriculum", "diagnostics", "compiler", "runtime"]"#;
    let long = format!("let labels = {array}\n");
    let wrapped = format(&long).unwrap();
    assert_ne!(wrapped, long);
    assert_eq!(
        format(&format!("let\n  labels\n  = {array}")),
        Some(wrapped.clone())
    );
    assert_eq!(format(&wrapped), Some(wrapped));

    for (input, expected) in [
        ("let\n  a: Int = 1", "let a: Int = 1"),
        ("let a:\n  Int = 1", "let a: Int = 1"),
        ("let a: Int\n  = 1", "let a: Int = 1"),
        ("let\n  a = 1", "let a = 1"),
        ("let a\n  = 1", "let a = 1"),
        ("pub let\n  a\n  :\n  Int\n  = 1", "pub let a: Int = 1"),
        ("let a: // type\n  Int = 1", "let a: // type\n  Int = 1"),
    ] {
        let tail = " // value\n// next\nlet b = 2\n";
        let expected = format!("{expected} // value\n\n// next\nlet b = 2\n");
        for source in [format!("{input}{tail}"), expected.clone()] {
            assert_eq!(format(&source).as_ref(), Some(&expected), "{source}");
        }
    }
}

#[test]
fn type_headers_after_semicolons_ignore_optional_breaks() {
    for (header, body) in [
        ("type Color", "| Red | Blue"),
        ("newtype Id", "Int"),
        ("pub alias Pair<A>", "{ a: A }"),
        ("type Color", "| Red\n  | Blue"),
    ] {
        let input = format!("let a = 1; {header}\n  = {body}\n");
        let expected = format!("let a = 1; {header} = {body}\n");
        assert_eq!(format(&input).as_ref(), Some(&expected), "{input}");
        assert_eq!(format(&expected).as_ref(), Some(&expected));
    }
    for source in [
        "let a = 1;\n\ntype Color = | Red | Blue\n",
        "let a = 1; type Color // note\n  = | Red | Blue\n",
    ] {
        assert_eq!(format(source).as_deref(), Some(source));
    }
}

#[test]
fn type_headers_ignore_optional_breaks() {
    for (input, expected) in [
        ("newtype Foo\n  = Int", "newtype Foo = Int"),
        ("newtype\nFoo = Int", "newtype Foo = Int"),
        ("type Foo\n  = | Bar", "type Foo = | Bar"),
        ("type Box<A>\n  = | Box A", "type Box<A> = | Box A"),
        (
            "pub\nopaque\ntype Foo\nderiving\nEq\n,\nShow\n= | Bar",
            "pub opaque type Foo deriving Eq, Show = | Bar",
        ),
        (
            "pub alias Pair<A>\n= { a: A }",
            "pub alias Pair<A> = { a: A }",
        ),
        (
            "struct Box<A>\nderiving Eq\n{ value: A }",
            "struct Box<A> deriving Eq { value: A }",
        ),
        (
            "trait Sized<A>\n{\n  fn size a: A -> Int\n}",
            "trait Sized<A> {\n  fn size a: A -> Int\n}",
        ),
        (
            "instance\nShow<{ x: Int }>\n{\n  fn show v: { x: Int } -> String = \"x\"\n}",
            "instance Show<{ x: Int }> {\n  fn show v: { x: Int } -> String = \"x\"\n}",
        ),
        // The reason and the variants keep the lines they were written on.
        (
            "deprecated \"old\"\ntype Foo\n=\n  | Bar\n  | Baz",
            "deprecated \"old\"\ntype Foo =\n  | Bar\n  | Baz",
        ),
        (
            "pub\ndeprecated\n\"old\" since\n\"0.3.0\"\nopaque type Foo\n= | Bar",
            "pub deprecated \"old\" since \"0.3.0\"\nopaque type Foo = | Bar",
        ),
        ("type Foo // name\n  = | Bar", "type Foo // name\n  = | Bar"),
        (
            "type Foo\n  // name\n  = | Bar",
            "type Foo\n  // name\n  = | Bar",
        ),
        (
            "deprecated \"old\" newtype Foo\n  = Int",
            "deprecated \"old\" newtype Foo = Int",
        ),
        (
            "type Foo\n  = | Left Int\n  | Right String",
            "type Foo = | Left Int\n  | Right String",
        ),
    ] {
        let tail = " // value\n// next\nlet b = 2\n";
        let expected = format!("{expected} // value\n\n// next\nlet b = 2\n");
        for source in [format!("{input}{tail}"), expected.clone()] {
            assert_eq!(format(&source).as_ref(), Some(&expected), "{source}");
        }
    }
}

#[test]
fn joins_short_if_conditions() {
    assert_condition_layout("let a = if True then 1 else 2\n");
}

#[test]
fn joins_else_if_conditions() {
    assert_condition_layout("let a = if False then 0 else if True then 1 else 2\n");
}

fn assert_condition_layout(source: &str) {
    let expected = format(source).unwrap();
    let (head, condition) = source.rsplit_once("if ").unwrap();
    let split = format!("{head}if\n  {condition}");
    assert_eq!(format(&split).unwrap(), expected);
    assert_eq!(format(&expected).unwrap(), expected);
}

#[test]
fn wraps_long_if_conditions() {
    let source = "let result = if firstCondition && secondCondition && thirdCondition then firstResult else secondResult\n";
    assert!(format(source).unwrap().lines().count() > 1);
    assert_condition_layout(source);
}

#[test]
fn preserves_comment_after_if() {
    let source = "let a = if // condition\n  True then 1 else 2\n";
    assert_eq!(format(source).unwrap(), source);
}

#[test]
fn match_and_do_openers_converge_across_line_breaks() {
    for (split, joined) in [
        (
            "match\ntrue { True -> 1; False -> 0 }",
            "match true { True -> 1; False -> 0 }",
        ),
        (
            "match true\n{ True -> 1; False -> 0 }",
            "match true { True -> 1; False -> 0 }",
        ),
        ("do\n{ pure 1 }", "do { pure 1 }"),
        (
            "match\nx\n{\nSome a -> a\nNone -> 0\n}",
            "match x {\nSome a -> a\nNone -> 0\n}",
        ),
    ] {
        let expected = format(&format!("let a = {joined}\n")).unwrap();
        assert_eq!(format(&format!("let a = {split}\n")).unwrap(), expected);
        assert_eq!(format(&expected).unwrap(), expected);
    }
    for expr in [
        "match // keep\nx { _ -> 0 }",
        "do // keep\n{ pure 1 }",
        "match x // keep\n{ _ -> 0 }",
    ] {
        let output = format(&format!("let a = {expr}\n")).unwrap();
        assert!(output.contains("// keep\n"));
        assert_eq!(format(&output).unwrap(), output);
    }
}

#[test]
fn local_let_headers_join_without_consuming_the_next_item() {
    for (header, flat) in [
        ("let x\n  = 1", "let x = 1"),
        ("let\n  x = 1", "let x = 1"),
        ("let x\n  : Int\n  = 1", "let x: Int = 1"),
        ("let x:\n  Int = 1", "let x: Int = 1"),
        ("let x =\n    1", "let x = 1"),
    ] {
        let source = format!("let a = {{\n  {header}\n  x\n}}\n");
        let expected = format!("let a = {{\n  {flat}\n  x\n}}\n");
        assert_eq!(
            format(&source).as_deref(),
            Some(expected.as_str()),
            "{source}"
        );
        assert_eq!(format(&expected).as_deref(), Some(expected.as_str()));
    }
    let commented = "let a = {\n  let x // value\n    = 1\n  x\n}\n";
    assert_eq!(format(commented).as_deref(), Some(commented));
}

#[test]
fn nested_items_count_the_following_comma() {
    for (outer, prefix, left, right, rest) in [
        ("[", "", "[", "]", r#"["c", "d"]]"#),
        ("[", "", "(", ")", r#"("c", "d")]"#),
        ("{", "xs: ", "[", "]", "y: 1 }"),
    ] {
        for overflow in [false, true] {
            let value = "a".repeat(76 + usize::from(overflow) - prefix.len());
            let child = format!(r#"{left}"{value}", "b"{right}"#);
            let source = format!("let a = {outer}{prefix}{child}, {rest}\n");
            let output = format(&source).unwrap();
            assert!(output.lines().all(|line| line.len() <= 88), "{output}");
            if !overflow {
                assert_eq!(
                    output.lines().nth(1).unwrap(),
                    format!("  {prefix}{child},")
                );
            }
            assert_eq!(format(&output).unwrap(), output);
        }
    }
}
