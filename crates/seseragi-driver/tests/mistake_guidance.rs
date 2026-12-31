//! A common mistake is one error, at the token that is wrong, with the way to
//! write it. Where the replacement is certain, applying the fix compiles.
use seseragi_driver::{compile_module, CompileInput};
use seseragi_syntax::Diagnostic;

const DECLARATIONS: &str = "\
type Shape deriving Show =
  | Rect { width: Int }
  | Empty
struct Point { x: Int, y: Int }
newtype Conf = { a: Int }
alias Row = { a: Int }
fn twice f: (Int -> Int) -> value: Int -> Int = f (f value)
";

fn errors(source: &str) -> Vec<Diagnostic> {
    compile_module(CompileInput::new("main.ssrg", "single-file/main", source))
        .err()
        .map(|artifact| artifact.diagnostics)
        .unwrap_or_default()
}

/// Checks the only error of `declaration` and returns the source with its fix.
fn assert_error(declaration: &str, message_key: &str, text: &str) -> Option<String> {
    let source = format!("{DECLARATIONS}{declaration}\npub effect fn main = println \"ok\"\n");
    let errors = errors(&source);
    let found = errors
        .iter()
        .map(|error| {
            (
                error.message_key.as_str(),
                &source[error.primary.start..error.primary.end],
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(found, [(message_key, text)], "{declaration}\n{errors:#?}");
    let edit = errors[0].fixes.first()?.edits.first()?;
    let mut fixed = source.clone();
    fixed.replace_range(edit.range.start..edit.range.end, &edit.replacement);
    Some(fixed)
}

fn assert_fixed(declaration: &str, message_key: &str, text: &str) {
    let fixed = assert_error(declaration, message_key, text)
        .unwrap_or_else(|| panic!("{declaration} has no fix"));
    assert_eq!(errors(&fixed), [], "{fixed}");
}

#[test]
fn a_constructor_a_struct_and_a_type_are_told_apart() {
    for (declaration, message_key, text) in [
        (
            "let a = Just { e: 1 }",
            "name.constructor-as-struct",
            "Just",
        ),
        (
            "let a = Rect { width: 1 }",
            "name.constructor-as-struct",
            "Rect",
        ),
        ("let a = Empty {}", "name.constructor-as-struct", "Empty"),
        (
            "fn f s: Shape -> Int = match s { Rect { width } -> width; _ -> 0 }",
            "name.constructor-as-struct",
            "Rect",
        ),
        ("let a = Point 1", "name.struct-as-function", "Point"),
        (
            "let a = Point ({ x: 1, y: 2 })",
            "name.struct-as-function",
            "Point",
        ),
        ("let a = Shape 1", "name.type-as-value", "Shape"),
        ("let a = Int \"3\"", "name.type-as-value", "Int"),
        (
            "let a = Conf { a: 1 }",
            "struct.construction-on-non-struct",
            "Conf",
        ),
        (
            "let a = Row { a: 1 }",
            "struct.construction-on-non-struct",
            "Row",
        ),
        (
            "let a = Shape { a: 1 }",
            "struct.construction-on-non-struct",
            "Shape",
        ),
        (
            "fn f c: Conf -> Int = match c { Conf { a } -> a }",
            "match.pattern-type-mismatch",
            "Conf { a }",
        ),
        ("let a = Pont { x: 1, y: 2 }", "name.unresolved", "Pont"),
    ] {
        assert_error(declaration, message_key, text);
    }
}

#[test]
fn the_label_says_how_to_write_it() {
    for (declaration, label) in [
        ("let a = Rect { width: 1 }", "write `Rect ({ ... })`"),
        ("let a = Empty {}", "write `Empty` alone"),
        ("let a = Point 1", "write `Point { ... }` with its fields"),
        ("let a = Conf { a: 1 }", "write `Conf ({ ... })`"),
        ("let a = Row { a: 1 }", "write `{ ... }` without the name"),
        ("let a = Shape { a: 1 }", "write one of its constructors"),
        (
            "fn f r: Row -> Int = match r { Row { a } -> a }",
            "write `{ ... }` without the name",
        ),
    ] {
        let errors = errors(&format!("{DECLARATIONS}{declaration}\n"));
        assert!(
            errors[0].related[0].message.ends_with(label),
            "{declaration}\n{errors:#?}"
        );
    }
}

#[test]
fn a_mistake_with_one_replacement_has_a_fix_that_compiles() {
    for (declaration, message_key, text) in [
        (
            "fn f a: Int -> Int = if a = 1 then 2 else 3",
            "parser.condition-equals",
            "=",
        ),
        (
            "effect fn f a: Int -> Unit with Console fails ConsoleError = do {\n  let b = 1\n  println (show (if a = b then 2 else 3))\n}",
            "parser.condition-equals",
            "=",
        ),
        (
            "fn f a: Maybe<Int> -> Int = match a {\n  Just x => x\n  Nothing -> 0\n}",
            "parser.fat-arrow",
            "=>",
        ),
        ("let f = \\x: Int => x + 1", "parser.fat-arrow", "=>"),
        (
            "fn f a: Maybe<Int> -> Int = match a {\n  case Just x -> x\n  Nothing -> 0\n}",
            "parser.match-case",
            "case",
        ),
        (
            "fn f a: Maybe<Int> -> Int = match a { Just x -> x, Nothing -> 0 }",
            "parser.match-arm-separator",
            ",",
        ),
        (
            "fn f a: Maybe<Int> -> Int = match a with {\n  Just x -> x\n  Nothing -> 0\n}",
            "parser.match-with",
            "with",
        ),
        (
            "effect fn f = do {\n  let x <- succeed \"a\"\n  println x\n}",
            "parser.bind-with-let",
            "let",
        ),
        (
            "effect fn f = do {\n  x = \"a\"\n  println x\n}",
            "parser.binding-without-let",
            "x",
        ),
        (
            "fn f a: Int -> Int = {\n  b = a + 1\n  b\n}",
            "parser.binding-without-let",
            "b",
        ),
        (
            "effect fn f = do {\n  for x in [1, 2] { println (show x) }\n  println \"b\"\n}",
            "parser.for-in",
            "in",
        ),
        ("let a = { x = 1 }", "parser.record-equals", "="),
        ("let a = { x: 1 y: 2 }", "record.field-separator", "y"),
        (
            "let a = { x: twice (\\n -> n + 1) 1 y: 2 }",
            "record.field-separator",
            "y",
        ),
        (
            "fn f n: Int -> Row = {\n  let row = { a: n\n    b: n }\n  { a: row.a }\n}",
            "record.field-separator",
            "b",
        ),
        (
            "let a = Point {\n  x: twice (\\n -> n + 1) 1\n  y: 2\n}",
            "record.field-separator",
            "y",
        ),
    ] {
        assert_fixed(declaration, message_key, text);
    }
}

#[test]
fn a_missing_part_is_an_error_where_it_is_missing() {
    for (declaration, message_key, text) in [
        (
            "fn f a: Int -> Int = if a == 1 then 2",
            "parser.if-without-else",
            "if",
        ),
        (
            "effect fn f = do {\n  if True then println \"a\"\n  println \"b\"\n}",
            "parser.if-without-else",
            "if",
        ),
        (
            "fn f a: Int -> Int = if a == 1 { 2 } else { 3 }",
            "parser.if-without-then",
            "{",
        ),
        (
            "let a = Point { x = 1, y = 2 }",
            "parser.record-equals",
            "=",
        ),
        (
            "let a = twice (\\n -> n + 1",
            "parser.bracket-not-closed",
            "(",
        ),
        ("let a = [1, 2", "parser.bracket-not-closed", "["),
        ("let a = show 1)", "parser.bracket-without-opening", ")"),
        ("let a = (1 + 2]", "parser.bracket-without-opening", "]"),
    ] {
        assert_error(declaration, message_key, text);
    }
}

/// Each arm is written on its own, so each has its own mistake.
#[test]
fn every_arm_with_the_mistake_is_reported_once() {
    let source = "fn f a: Maybe<Int> -> Int = match a {\n  Just x => x\n  Nothing => 0\n}\n";
    let errors = errors(source);
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors
        .iter()
        .all(|error| error.message_key == "parser.fat-arrow"));
}

#[test]
fn another_error_of_the_same_declaration_stays_where_it_is() {
    for declaration in [
        "let a = (1 + )",
        "fn f a: Int -> Int = if a == 1 then (2 + ) else 3",
        "let a = { f: \\x: Int -> x +, g: 1 }",
    ] {
        let errors = errors(&format!("{DECLARATIONS}{declaration}\n"));
        assert_eq!(
            errors[0].message_key, "parser.expected-expression",
            "{errors:#?}"
        );
    }
    let errors =
        errors("effect fn f = do {\n  let a = { x = 1 }\n  let b = 1 +\n  println \"x\"\n}\n");
    let keys = errors
        .iter()
        .map(|error| error.message_key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(keys[0], "parser.record-equals", "{errors:#?}");
}

/// A general error can reach over the statements after it.
#[test]
fn an_error_of_an_earlier_statement_is_not_replaced() {
    for declaration in [
        "fn f a: Int -> Int = {\n  let b = (1 + )\n  if a = 1 then b else 3\n}",
        "fn f a: Int -> Int = {\n  let b = (1 + ); if a = 1 then b else 3\n}",
        "effect fn f = do {\n  let a = (1 + )\n  x = 1\n  println \"x\"\n}",
    ] {
        let source = format!("{DECLARATIONS}{declaration}\n");
        let start = source.find("let ").expect("the first statement");
        let end = source.find("+ )").expect("the broken expression") + "+ )".len();
        let errors = errors(&source);
        assert_eq!(
            errors[0].message_key, "parser.expected-expression",
            "{errors:#?}"
        );
        assert!(
            (start..end).contains(&errors[0].primary.start),
            "{errors:#?}"
        );
    }
}

#[test]
fn a_fat_arrow_that_the_module_names_is_an_operator() {
    for source in [
        "operator infixl 5 => left: Int -> right: Int -> Int = left + right\nfn f a: Int -> Int = a => (1 + )\n",
        "type T = | T Int\nimpl T {\n  operator => self -> right: T -> T = right\n}\nfn f a: T -> T = a => (1 + )\n",
        "import { operator => } from \"./arrow\"\nfn f a: Int -> Int = a => (1 + )\n",
    ] {
        let errors = errors(source);
        assert!(
            errors
                .iter()
                .all(|error| error.message_key != "parser.fat-arrow"),
            "{errors:#?}"
        );
        assert!(!errors.is_empty());
    }
    let errors = errors("fn f a: Int -> Int = match a {\n  1 => 2\n  _ => 0\n}\n");
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors
        .iter()
        .all(|error| error.message_key == "parser.fat-arrow"));
}

#[test]
fn a_misspelled_name_in_a_list_is_not_a_field() {
    let declaration = "fn g a: Int -> Int = a\nfn f a: Int -> { xs: List<Int> } = ";
    for value in ["{ xs: g tyop : `[] }", "{ xs: g tyop : 1 : `[] }"] {
        let errors = errors(&format!("{declaration}{value}\n"));
        assert!(
            errors
                .iter()
                .any(|error| error.message_key == "name.unresolved"),
            "{errors:#?}"
        );
        assert!(
            errors
                .iter()
                .all(|error| error.message_key != "record.field-separator"),
            "{errors:#?}"
        );
    }
}

#[test]
fn a_form_that_only_looks_like_a_mistake_compiles() {
    let source = "\
import * as int from \"std/int\"
type Shape deriving Show =
  | Rect { width: Int }
  | Empty
struct Cell { rest: List<Int>, run: Int -> Int }
operator infixl 4 => left: Int -> right: Int -> Int = left * 10 + right
fn case in: Int -> Int = in + 1
fn width s: Shape -> Int = match s {
  Rect ({ width }) -> case width
  Empty -> 1 => 2
}
let cell = Cell {
  rest: 1 : `[2],
  run: \\x -> if x == 1
    then 2
    else 3
}
let parsed = int.InvalidIntDigit { offset: 1, radix: 10 }
pub effect fn main = do {
  for n <- [1, 2] { println (show n) }
  let other = {
    let inner = 1
    inner
  }
  println (show (width (Rect ({ width: 1 })), cell.run other, parsed))
}
";
    assert_eq!(errors(source), []);
}

/// The parser drops the whole expression, but the error points at the token
/// where it stopped. `^` marks that place, just before the token.
#[test]
fn a_general_error_points_at_the_place_inside_the_expression() {
    for marked in [
        "let a = 1 + (2 * ^)\n",
        "let a = [1, 2 +^, 3]\n",
        "let a = show (\\x: Int -> x +^)\n",
        "let a = `x ${1 + (2 * ^)}`\n",
        "let a = if True then ^else 3\n",
        "let a = 1 +^\nlet b = 2\n",
        "fn f x: Int -> Int = {\n  let a = 1 +^\n  let b = 2\n  x\n}\n",
        "fn f x: Int -> Int = {\n  let r = { a: 1, b: (2 +^) }\n  x\n}\n",
        "fn f x: Int -> Int = match x {\n  1 -> (2 * ^)\n  _ -> 3\n}\n",
        "effect fn f = do {\n  x <- show (1 + ^)\n  println x\n}\n",
    ] {
        let place = marked.find('^').expect("a marked place");
        let source = marked.replacen('^', "", 1);
        let errors = errors(&source);
        assert_eq!(errors.len(), 1, "{source}\n{errors:#?}");
        assert_eq!(errors[0].message_key, "parser.expected-expression");
        assert_eq!(errors[0].primary.start, place, "{source}\n{errors:#?}");
    }
}

#[test]
fn a_pattern_as_a_lambda_parameter_is_named() {
    for (source, text) in [
        ("let a = \\(x, y) -> x\n", "("),
        ("let a = map (\\n (x, y) -> x) [1]\n", "("),
        (
            "effect fn f = do {\n  let a = map (\\{ x } -> x) []\n  println a\n}\n",
            "{",
        ),
    ] {
        let errors = errors(source);
        assert_eq!(errors.len(), 1, "{source}\n{errors:#?}");
        assert_eq!(errors[0].message_key, "parser.lambda-parameter");
        let primary = errors[0].primary;
        assert_eq!(&source[primary.start..primary.end], text);
    }
}

#[test]
fn a_declaration_that_a_body_cannot_hold_is_named() {
    let in_do =
        |item: &str| format!("effect fn f = do {{\n  println \"a\"\n  {item}\n  println \"b\"\n}}");
    let in_block = |item: &str| format!("fn f n: Int -> Int = {{\n  {item}\n  n\n}}");
    for (item, text) in [
        ("fn inner n: Int -> Int = n * 2", "fn"),
        ("effect fn inner n: Int = println (show n)", "effect"),
        (
            "rec {\n    fn a n: Int -> Int = b n\n    fn b n: Int -> Int = a n\n  }",
            "rec",
        ),
    ] {
        assert_error(&in_do(item), "parser.function-in-do", text);
        assert_error(
            &in_do(&format!("pub {item}")),
            "parser.function-in-do",
            "pub",
        );
        let source = format!("{DECLARATIONS}{}\n", in_block(item));
        assert_eq!(errors(&source), [], "{item}");
    }
    for item in [
        "type T = | A | B",
        "type T =\n    | A\n    | B",
        "type T<A> deriving Eq, Show =\n    | A A\n    | B",
        "alias T = { a: Int }",
        "newtype T = { a: Int }",
        "pub type T = | A | B",
        "trait T<A> { fn t self: A -> Int }",
        "instance Show<Point> {\n    fn show self: Point -> String = \"p\"\n  }",
        "instance<A> Show<Maybe<Maybe<A>>>\n  where Show<A>, Eq<A> {\n    fn show self: Maybe<Maybe<A>> -> String = \"p\"\n  }",
        "impl Point {\n    fn sum self: Point -> Int = self.x + self.y\n  }",
    ] {
        let word = item.split([' ', '<']).next().unwrap();
        assert_error(&in_do(item), "parser.declaration-in-body", word);
        assert_error(&in_block(item), "parser.declaration-in-body", word);
    }
}

#[test]
fn a_declaration_word_as_the_name_of_a_value_compiles() {
    let source = "\
fn type value: Maybe<Int> -> Int = match value {
  Just n -> n
  Nothing -> 0
}
effect fn struct value: Maybe<Int> = println (show value)
pub effect fn main = do {
  let impl = 1
  struct Nothing
  println (show {
    type Nothing
  })
}
";
    assert_eq!(errors(source), []);
}

#[test]
fn another_error_after_a_declaration_word_stays_where_it_is() {
    for (source, message_key, text) in [
        (
            "effect fn f = do {\n  let r = { type Nothing, b: 1 }\n  println \"x\"\n}",
            "parser.expected-expression",
            ",",
        ),
        (
            "fn type x: Maybe<Int> -> Int = 1\nfn f a: Int -> Int = { type Nothing + }",
            "parser.expected-expression",
            "}",
        ),
        (
            "fn go type: Maybe<Int> -> Int = match type {\n  Nothing -> 1\n  type Just -> 2\n}",
            "parser.expected-pattern",
            "type Just",
        ),
        (
            "fn impl x: Point -> Int = 1\nfn f a: Int -> Int = { impl Point { x: 1, y: 2 } + }",
            "parser.expected-expression",
            "}",
        ),
    ] {
        assert_error(source, message_key, text);
    }
}
