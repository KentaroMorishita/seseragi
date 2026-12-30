use seseragi_formatter::{format_cst_range, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format_from(source: &str, start: usize) -> String {
    let tokens = lex("probe.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    let edits = format_cst_range(&tokens, &cst, start..source.len(), FormatOptions::default());
    let mut formatted = source.to_owned();
    for edit in edits.into_iter().rev() {
        formatted.replace_range(edit.range, &edit.text);
    }
    formatted[start..].to_owned()
}

#[test]
fn a_declaration_after_an_unclosed_bracket_is_formatted_as_if_alone() {
    for broken in [
        "pub let x: Int = (1 + 2",
        "let x = f [(1",
        "let x = #[1, 2",
        "let x = (1 + 2]",
        "alias F = Array<(Int",
    ] {
        for following in [
            "pub let ok: Int = 1 + 2\n",
            "pub let ok: Int=1+2\n",
            "struct Q {a:Int,b:Int}\n",
            "pub effect fn m=do {\n  println \"a\"\n    println (show (1+2))\n}\n",
            "impl Q {\n  fn f self -> Int=1\n  fn g self -> Int=2\n}\n",
        ] {
            let source = format!("{broken}\n\n{following}");
            assert_eq!(
                format_from(&source, broken.len() + 2),
                format_from(following, 0),
                "{source}"
            );
        }
    }
}
