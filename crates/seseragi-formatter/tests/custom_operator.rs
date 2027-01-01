use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    format_cst(&tokens, &cst).text
}

#[test]
fn joins_custom_operator_headers() {
    for visibility in ["", "pub "] {
        for (params, ty) in [("", "Int"), ("<A>", "A")] {
            for fixity in ["infixl", "infixr", "infix"] {
                let head = format!(
                    "{visibility}operator{params} {fixity} 4 <+> a: {ty} -> b: {ty} -> {ty}"
                );
                let tail = "= a\nlet result = 1 <+> 2\n";
                let expected = format!("{head} {tail}");
                assert_eq!(format(&format!("{head}\n  {tail}")), expected);
                assert_eq!(format(&expected), expected);
            }
        }
    }
}

#[test]
fn respects_comments_and_standard_operator_members() {
    for source in [
        "pub operator<A> infix 4 <+> a: A -> b: A -> A // first\n  = a\n",
        "impl Score {\n  operator + self -> bonus: Int -> Score = self\n\n  operator - self -> bonus: Int -> Score = self\n}\n",
    ] {
        assert_eq!(format(source), source);
    }
}
