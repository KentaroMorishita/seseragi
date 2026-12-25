//! A line break between type arguments never changes the result.

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens};

fn format(source: &str) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    assert!(cst.errors.is_empty(), "{source}\n{:?}", cst.errors);
    format_cst(&tokens, &cst).text
}

#[test]
fn joins_type_arguments_in_every_position() {
    for line in [
        "fn f a: { x: Either<Int, Bool> } -> b: Int -> Int = 1\n",
        "fn f a: (Either<Int, Bool>, Int) -> Int = 1\n",
        "let f: { x: Either<Int, Bool> } = 1\n",
        "let f = { x: g<Int, Bool> 1 }\n",
        "alias T = { x: Map<Int, Either<Int, Bool>> }\n",
    ] {
        assert_eq!(format(line), line);
        let open = line.find('<').unwrap() + 1;
        for (position, _) in line.match_indices(", ") {
            if position < open || position > line.rfind('>').unwrap() {
                continue;
            }
            for broken in [",\n", ",\n      ", "\n  , "] {
                let mut source = line.to_owned();
                source.replace_range(position..position + 2, broken);
                assert_eq!(format(&source), line, "{source}");
            }
        }
        let mut source = line.to_owned();
        source.insert_str(open, "\n    ");
        assert_eq!(format(&source), line, "{source}");
    }
}
