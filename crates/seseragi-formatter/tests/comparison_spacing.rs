//! A comparison keeps its spaces, and type arguments have none.

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    format_cst(&tokens, &cst).text
}

#[test]
fn keeps_the_spaces_around_comparisons() {
    for source in [
        "let x = a < (b)\n",
        "let x = a < B\n",
        "let x = A < b\n",
        "let x = a < (b) && c > d\n",
        "let x = A < B && C > D\n",
        "let x = f a < G b || c > (d)\n",
        "let x = [A < B, C > d]\n",
        "let x = (a < (b), c > d)\n",
        "let x = { p: a < (b), q: c > d }\n",
        "let x = if a < (b) then c > d else False\n",
        "let x = f<Int> a < (b) && c > d\n",
        "let x = (1, \"a\") < (1, \"b\")\n",
        "let x = Point { x: 1 } < Point { x: 2 }\n",
        "operator infixl 4 <.> a: Int -> b: Int -> Int = a\n",
        "operator infixl 4 <:> a: Int -> b: Int -> Int = a\n",
    ] {
        assert_eq!(format(source), source);
    }
    // A `<` that touches its operands still compares when no `>` closes types.
    assert_eq!(format("let x = a<(2)\n"), "let x = a < (2)\n");
    assert_eq!(format("let x = a<B && c > d\n"), "let x = a < B && c > d\n");
}

#[test]
fn does_not_turn_a_comparison_into_type_arguments() {
    // `id <Int> 3` chains two comparisons, which is an error.
    let source = "let x = id <Int> 3\n";
    assert!(!format(source).contains("id<Int>"));
}

#[test]
fn closes_the_space_before_type_arguments() {
    for (source, expected) in [
        (
            "let x: Maybe <Int> = Nothing\n",
            "let x: Maybe<Int> = Nothing\n",
        ),
        ("fn id <A> v: A -> A = v\n", "fn id<A> v: A -> A = v\n"),
        (
            "fn f a: Either <Int, Maybe <Int>> -> Int = 1\n",
            "fn f a: Either<Int, Maybe<Int>> -> Int = 1\n",
        ),
        (
            "struct Box <A> { value: A }\n",
            "struct Box<A> { value: A }\n",
        ),
        ("let x = f<(Int, Int)> a\n", "let x = f<(Int, Int)> a\n"),
        ("let x = f<{ a: Int }> b\n", "let x = f<{ a: Int }> b\n"),
    ] {
        assert_eq!(format(source), expected);
        assert_eq!(format(expected), expected);
    }
}

#[test]
fn reads_every_type_as_a_type_argument() {
    for source in [
        "let x: Array<{ a: Int, b?: Maybe<Int> }> = []\n",
        "let x: Array<{ b?: Int }> = []\n",
        "let x = f<{ b?: Int }> a\n",
        "fn f a: Maybe<Int -> { b?: Int } -> Int> -> Int = 1\n",
        "fn f a: Maybe<m.T<Int>> -> Int = 1\n",
        "fn f<F<_>, A> a: F<A> -> Int = 1\n",
        "fn f a: Maybe<()> -> Int = 1\n",
        "fn f<R, S> a: Maybe<Effect<R & S, Never, Int>> -> Int = 1\n",
    ] {
        assert_eq!(format(source), source);
    }
}
