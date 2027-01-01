//! The `?` of an optional field stays with the name of the field.

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format_source(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    format_cst(&tokens, &cst).text
}

fn assert_format(source: &str, expected: &str) {
    assert_eq!(format_source(source), expected);
    assert_eq!(format_source(expected), expected);
}

#[test]
fn writes_no_space_before_the_marker() {
    for spelling in ["b?: Int", "b?:Int", "b ?: Int", "b ? : Int"] {
        assert_format(
            &format!("alias P = {{ a: Int, {spelling}, c?: (Int, Int), d ?: Int }}\n"),
            "alias P = { a: Int, b?: Int, c?: (Int, Int), d?: Int }\n",
        );
    }
}

#[test]
fn writes_spaces_around_a_custom_operator_with_the_same_spelling() {
    let operator = "operator infixl 5 ?: left: Int -> right: Int -> Int = left\n";
    for value in ["a ?: b", "(a, a ?: b)", "`[a, a ?: b]", "1 ?: 2"] {
        let source = format!("{operator}let c = {value}\n");
        assert_format(&source, &format!("{operator}\nlet c = {value}\n"));
    }
}
