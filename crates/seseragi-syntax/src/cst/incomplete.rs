//! Marks what an unfinished `import` or custom operator declaration lacks.
//! What is wrong in a finished one is left to the declaration checks.
use super::{CstError, CstMissing, CstNode, CstParser};
use crate::token::TokenKind;

/// The error node of the first gap in the declaration that `keyword` starts.
pub(super) fn gap_node(parser: &mut CstParser<'_>, keyword: usize, end: usize) -> Option<CstNode> {
    let (kind, gap) = match parser.raw_at(keyword) {
        Some("import") => ("error-import", missing_in_import(parser, keyword, end)),
        Some("operator") => ("error-operator", missing_in_operator(parser, keyword, end)),
        _ => return None,
    };
    let (expected, last) = gap?;
    let at_token = last + 1;
    parser.missing.push(CstMissing {
        expected: expected.to_owned(),
        at_token,
        at_byte: parser.tokens[last].end,
    });
    parser.errors.push(CstError {
        code: "SES-P0001".to_owned(),
        start_token: at_token,
        end_token: at_token,
    });
    Some(CstNode::new(kind, at_token, at_token, Vec::new()))
}

/// What is expected, and the last token before the gap.
type Gap = (&'static str, usize);

fn missing_in_import(parser: &CstParser<'_>, keyword: usize, end: usize) -> Option<Gap> {
    let next = |index: usize| parser.next_significant_token(index + 1, end);
    let Some(clause) = next(keyword) else {
        return Some(("import-items", keyword));
    };
    let mut last = keyword;
    match parser.raw_at(clause) {
        Some("from") => return Some(("import-items", keyword)),
        Some("*") => {
            last = clause;
            for expected in ["as", "identifier"] {
                match next(last) {
                    Some(index)
                        if (parser.raw_at(index) != Some("from")
                            || next(index)
                                .is_some_and(|after| parser.raw_at(after) == Some("from")))
                            && (expected != "as" || parser.raw_at(index) == Some("as")) =>
                    {
                        last = index;
                    }
                    _ => return Some((expected, last)),
                }
            }
        }
        Some("{") => {
            last = clause;
            loop {
                let Some(index) = next(last) else {
                    return Some(("}", last));
                };
                if parser.kind_at(index) == Some(TokenKind::PunctuationBraceRight) {
                    last = index;
                    break;
                }
                // `from "…"` or the next declaration follows an open brace.
                let specifier = parser.raw_at(index) == Some("from")
                    && next(index).and_then(|after| parser.kind_at(after))
                        == Some(TokenKind::LiteralString);
                if specifier || starts_declaration(parser, last, index) {
                    return Some(("}", last));
                }
                last = index;
            }
        }
        // Not an import clause at all.
        _ => {}
    }
    let mut from = next(last);
    if last == keyword {
        while from.is_some_and(|index| parser.raw_at(index) != Some("from")) {
            last = from.expect("checked above");
            from = next(last);
        }
    }
    match from {
        Some(index) if parser.raw_at(index) == Some("from") => match next(index) {
            Some(specifier) if parser.kind_at(specifier) == Some(TokenKind::LiteralString) => None,
            _ => Some(("module-specifier", index)),
        },
        _ => Some(("from", last)),
    }
}

/// Whether the token at `index`, after `previous`, starts a declaration rather
/// than an import item. Words such as `type` also name items, so they count
/// only where no item can stand.
fn starts_declaration(parser: &CstParser<'_>, previous: usize, index: usize) -> bool {
    let item_expected = matches!(parser.raw_at(previous), Some("{" | "," | "as" | "operator"));
    match parser.raw_at(index) {
        Some("pub" | "let" | "fn" | "effect") => true,
        Some(
            "type" | "alias" | "struct" | "trait" | "instance" | "impl" | "import" | "foreign"
            | "operator",
        ) => !item_expected,
        _ => false,
    }
}

fn missing_in_operator(parser: &CstParser<'_>, keyword: usize, end: usize) -> Option<Gap> {
    let next = |index: usize| parser.next_significant_token(index + 1, end);
    let last_token = parser.previous_significant_token(end)?;
    let first = next(keyword);
    let fixity = first.and_then(|first| {
        (first..end)
            .find(|index| matches!(parser.raw_at(*index), Some("infix" | "infixl" | "infixr")))
    });
    let Some(fixity) = fixity else {
        let type_parameters = first.is_some_and(|first| parser.raw_at(first) == Some("<"));
        // A finished declaration with another word here is wrong, not unfinished.
        let finished = parser
            .find_significant_token(keyword + 1, end, |kind| kind == TokenKind::OperatorEquals)
            .is_some();
        return (!finished)
            .then_some(("fixity", if type_parameters { last_token } else { keyword }));
    };
    let precedence = next(fixity).filter(|index| {
        parser
            .raw_at(*index)
            .is_some_and(|raw| raw.parse::<u32>().is_ok())
    });
    let Some(precedence) = precedence else {
        return Some(("precedence", fixity));
    };
    let Some(spelling) = next(precedence) else {
        return Some(("operator", precedence));
    };
    parser
        .find_significant_token(spelling + 1, end, |kind| kind == TokenKind::OperatorEquals)
        .is_none()
        .then_some(("=", last_token))
}

#[cfg(test)]
mod tests {
    use crate::{parse_cst, parse_diagnostics};

    // (source, what is expected, the byte where it is missing)
    const UNFINISHED: [(&str, &str, usize); 14] = [
        ("import", "import-items", 6),
        ("pub import", "import-items", 10),
        ("import { x }", "from", 12),
        ("import { x } from", "module-specifier", 17),
        ("import { x", "}", 10),
        ("import { x from \"lib\"", "}", 10),
        ("import * from \"lib\"", "as", 8),
        ("import * as from \"lib\"", "identifier", 11),
        ("import * as lib", "from", 15),
        ("operator", "fixity", 8),
        ("operator infixl", "precedence", 15),
        ("operator infixl 4", "operator", 17),
        ("operator infixl 4 <~>", "=", 21),
        ("operator infixl 4 <~> left: Int -> Int", "=", 38),
    ];

    #[test]
    fn an_unfinished_declaration_marks_what_is_missing() {
        for (source, expected, at_byte) in UNFINISHED {
            for tail in ["", "\npub let next: Int = 1"] {
                let source = format!("{source}{tail}");
                let cst = parse_cst("main.ssrg", &source);
                assert_eq!(
                    cst.root.end_token,
                    cst.root.children.last().unwrap().end_token
                );
                let gaps: Vec<_> = cst
                    .missing
                    .iter()
                    .map(|gap| (gap.expected.as_str(), gap.at_byte))
                    .collect();
                assert_eq!(gaps, [(expected, at_byte)], "{source}");
                assert_eq!(cst.errors.len(), 1, "{source}");
                let gap = &cst.root.children[0].children;
                assert!(
                    gap.iter().any(|node| node.kind.starts_with("error-")
                        && node.start_token == cst.missing[0].at_token),
                    "{source}"
                );
                // An open brace takes the lines after it.
                let separate = !tail.is_empty() && expected != "}";
                assert_eq!(
                    cst.root.children.len(),
                    1 + usize::from(separate),
                    "{source}"
                );
                let diagnostics = parse_diagnostics("main.ssrg", &source).diagnostics;
                assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
                assert_ne!(diagnostics[0].message_key, "parser.expected-expression");
            }
        }
    }

    #[test]
    fn a_finished_declaration_marks_nothing() {
        for source in [
            "import { x } from \"lib\"",
            "pub import { x, Y as Z, operator <~> } from \"lib\"",
            "import {\n  x,\n  // note\n  y,\n} from \"lib\"",
            "import * as lib from \"lib\"",
            "import {} from \"lib\"",
            "import * as from from \"lib\"",
            "import { alias, type as import } from \"lib\"",
            "operator infixl 4 <~> left: Int -> right: Int -> Int = left",
            "operator prefix 4 ~ x: Int -> Int = x",
            "pub operator<A> infixr 4 <~> left: A -> right: A -> A = left",
        ] {
            let cst = parse_cst("main.ssrg", source);
            assert!(cst.missing.is_empty(), "{source}: {:?}", cst.missing);
            assert!(cst.errors.is_empty(), "{source}: {:?}", cst.errors);
        }
    }
}
