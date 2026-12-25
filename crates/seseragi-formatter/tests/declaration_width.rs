use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens, TokenKind};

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
