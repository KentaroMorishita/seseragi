use seseragi_formatter::{format_cst_range, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens};

#[test]
fn missing_token_at_declaration_boundary_does_not_block_next_declaration() {
    let source = "type Empty\npub let ok: Int=1+2\n";
    let tokens = lex("probe.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());

    assert_eq!(cst.root.children.len(), 2);
    let first = &cst.root.children[0];
    let second = &cst.root.children[1];
    assert_eq!(cst.missing.len(), 1);
    assert_eq!(cst.missing[0].at_token, first.end_token);
    assert_eq!(first.end_token, second.start_token);

    let first_edits = format_cst_range(
        &tokens,
        &cst,
        0.."type Empty".len(),
        FormatOptions::default(),
    );
    assert!(first_edits.is_empty(), "{first_edits:?}");

    let second_start = source.find("pub let ok").unwrap();
    let second_edits = format_cst_range(
        &tokens,
        &cst,
        second_start..source.len() - 1,
        FormatOptions::default(),
    );
    assert!(
        !second_edits.is_empty(),
        "expected edit for valid second declaration"
    );

    let mut formatted = source.to_owned();
    for edit in second_edits.into_iter().rev() {
        formatted.replace_range(edit.range, &edit.text);
    }
    assert_eq!(formatted, "type Empty\npub let ok: Int = 1 + 2\n");
}
