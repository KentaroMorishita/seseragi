//! Formats sources whose long lines break around braces, at the default width
//! and at the narrow width the Playground can choose.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use seseragi_formatter::{format_cst_with_options, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens, CstNode, Token, TokenKind};

const WIDTHS: [usize; 2] = [88, 48];

fn format(source: &str, width: usize) -> String {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    format_cst_with_options(&tokens, &cst, FormatOptions::new(width)).text
}

/// The source's syntax tree as nested `complete-*` nodes with their tokens,
/// or `None` when it has syntax errors.
fn tree(source: &str) -> Option<String> {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    if !cst.errors.is_empty() || !cst.missing.is_empty() {
        return None;
    }
    let mut shape = String::new();
    write_tree(&cst.root, &tokens.tokens, &mut shape);
    Some(shape)
}

fn write_tree(node: &CstNode, tokens: &[Token], shape: &mut String) {
    let complete = node.kind.starts_with("complete-");
    if complete {
        let text: Vec<_> = tokens[node.start_token..node.end_token]
            .iter()
            .filter(|token| {
                !matches!(
                    token.kind,
                    TokenKind::TriviaSpace
                        | TokenKind::TriviaNewline
                        | TokenKind::TriviaComment
                        | TokenKind::Eof
                )
            })
            .map(|token| token.raw.as_str())
            .collect();
        shape.push_str(&format!("({} {}", node.kind, text.join(" ")));
    }
    for child in &node.children {
        write_tree(child, tokens, shape);
    }
    if complete {
        shape.push(')');
    }
}

/// Why formatting `source` at `width` is not stable, if it is not.
fn problem(source: &str, width: usize) -> Option<String> {
    let before = tree(source)?;
    let first = format(source, width);
    if tree(&first).as_ref() != Some(&before) {
        return Some(format!("width {width} changed the syntax tree:\n{first}"));
    }
    let second = format(&first, width);
    (second != first).then(|| {
        format!("width {width} changed on the second pass:\n--- first\n{first}--- second\n{second}")
    })
}

fn assert_stable(source: &str) {
    for width in WIDTHS {
        if let Some(problem) = problem(source, width) {
            panic!("{problem}");
        }
    }
}

#[test]
fn a_long_inline_block_breaks_at_its_braces() {
    let source = "pub effect fn main -> Unit with Console fails ConsoleError = do {
  let numbers = [1, 2]
  for number <- numbers { println (\"a long enough message to pass the width: \" + show (number + 1)) }
}
";
    assert_eq!(
        format(source, 88),
        "pub effect fn main -> Unit with Console fails ConsoleError = do {
  let numbers = [1, 2]
  for number <- numbers {
    println (\"a long enough message to pass the width: \" + show (number + 1))
  }
}
"
    );
    assert_stable(source);
}

#[test]
fn an_inline_do_past_the_width_by_its_indent_settles_in_one_pass() {
    let source = "fn pick a: Int -> Int = {
  let r = boxed $ do { first; second xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx }
  r
}
";
    assert_eq!(
        format(source, 88),
        "fn pick a: Int -> Int = {
  let r = boxed $ do { first;
    second xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx }
  r
}
"
    );
}

#[test]
fn an_inline_block_settles_at_every_width_around_its_length() {
    let expressions = [
        "do { first; second value }",
        "boxed $ do { first; second value }",
        "boxed (do { first; second value; third })",
        "boxed $ do { first; inner $ do { second value; third } }",
        "boxed { let b = 1; second value }",
        "boxed $ match a { 0 -> first; _ -> second value }",
        "boxed { head: 1, tail: do { first; second value } }",
    ];
    let contexts = [
        ("let r = ", "\n"),
        ("fn pick a: Int -> Int = {\n  let r = ", "\n  r\n}\n"),
        (
            "fn pick a: Int -> Int = {\n  let q = {\n    let r = ",
            "\n    r\n  }\n  q\n}\n",
        ),
        (
            "fn pick a: Int -> Int = match a {\n  0 -> ",
            "\n  _ -> 1\n}\n",
        ),
    ];
    for expression in expressions {
        for (before, after) in contexts {
            let source = format!("{before}{expression}{after}");
            assert!(tree(&source).is_some(), "invalid source:\n{source}");
            let longest = source.lines().map(str::len).max().unwrap_or_default();
            for width in 20..=longest + 2 {
                if let Some(problem) = problem(&source, width) {
                    panic!("{problem}");
                }
            }
        }
    }
}

#[test]
fn a_long_single_field_record_breaks_at_its_braces() {
    assert_stable(
        "fn keep<A, B> first: A -> second: B -> A = first
let partial: { apply: String -> Int } = { apply: keep 42 }
let record: { run: Array<Int> -> Array<Int> } = { run: keep [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] }
",
    );
}

#[test]
fn a_record_type_in_an_instance_header_stays_on_its_line() {
    let source = "trait Tag<A> {
  fn tag value: A -> String
}
struct Box<A> { item: A }
instance Tag<Box<{}>> {
  fn tag value: Box<{}> -> String = \"empty\"
}
instance Tag<Box<{ a: Int }>> {
  fn tag value: Box<{ a: Int }> -> String = \"one\"
}
";
    assert_eq!(format(source, 88), source);
    assert_stable(source);
}

#[test]
fn a_comparison_without_spaces_does_not_reach_an_earlier_trait() {
    let source = "trait Size<A> {
  fn size value: A -> Int
}

fn clamp value: Int -> { value: Int } = if value>3 then { value: 3 } else { value: value }
";
    assert_eq!(
        format(source, 88),
        "trait Size<A> {
  fn size value: A -> Int
}

fn clamp value: Int -> { value: Int } =
  if value > 3 then { value: 3 } else { value: value }
"
    );
    assert_stable(source);
}

#[test]
fn a_one_line_instance_settles_in_one_pass() {
    let source = "instance Render<Mode> { fn render value: Mode -> String = match value { Compact -> \"compact\"
    Wide -> \"wide\" } }
";
    assert_eq!(
        format(source, 88),
        "instance Render<Mode> {
  fn render value: Mode -> String = match value { Compact -> \"compact\"
    Wide -> \"wide\" }
}
"
    );
    assert_stable(source);
    assert_stable(
        "instance Render<Mode> { fn render value: Mode -> String = match value {
Compact -> \"compact\"
Detailed -> \"detailed\"
}
fn other value: Mode -> String = \"x\" }
",
    );
}

#[test]
fn long_variant_lines_keep_one_variant_per_line() {
    assert_stable(
        "type Action =
  | Prepare | Run | Failure | Defect | Cleanup | Nested
  | Open | Read | Release | Resume | Cancel | Finish
  | Detach | Dispose | Reload
type Key = | Key { identity: Int, state: Array<Array<Array<Int>>> }
",
    );
}

#[test]
fn a_condition_does_not_break_before_its_prefix_operator() {
    assert_stable(
        "fn bools<Bool> x: Bool -> (Bool, Array<String>) = {
  let negated = if ! (1 == 2) && 3 >= 2 then \"yes\" else \"no\"
  (x, [negated])
}
",
    );
}

#[test]
fn a_recovered_syntax_error_is_left_as_written() {
    let source = "fn recover value: Label -> String =
  match value {
    Missing ->
    Present item -> item
  }
";
    for width in WIDTHS {
        assert_eq!(format(source, width), source);
    }
}

fn collect_sources(directory: &Path, sources: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("readable source directory") {
        let path = entry.expect("readable directory entry").path();
        let name = path.file_name().and_then(|name| name.to_str());
        if path.is_dir() {
            if !matches!(name, Some("node_modules" | "dist" | ".seseragi")) {
                collect_sources(&path, sources);
            }
        } else if path
            .extension()
            .is_some_and(|extension| extension == "ssrg")
        {
            sources.push(path);
        }
    }
}

#[test]
fn official_sources_keep_their_tree_and_settle_at_each_width() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    collect_sources(&root.join("examples"), &mut sources);
    collect_sources(&root.join("apps"), &mut sources);
    collect_sources(&root.join("crates/seseragi-formatter/tests"), &mut sources);
    sources.sort();
    assert!(sources.len() > 1000, "only {} sources", sources.len());

    let workers = thread::available_parallelism().map_or(1, usize::from);
    let problems: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = sources
            .chunks(sources.len().div_ceil(workers))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .flat_map(|path| {
                            let source = fs::read_to_string(path).expect("readable source");
                            WIDTHS.into_iter().filter_map(move |width| {
                                let problem = problem(&source, width)?;
                                Some(format!("{}: {problem}", path.display()))
                            })
                        })
                        .collect()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| -> Vec<String> { handle.join().expect("worker") })
            .collect()
    });
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems[..problems.len().min(10)].join("\n\n"),
    );
}
