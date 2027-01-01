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
        let text: Vec<&Token> = tokens[node.start_token..node.end_token]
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
            .collect();
        shape.push_str(&format!("({}", node.kind));
        for (position, token) in text.iter().enumerate() {
            // `values[0]` is an index and `values [0]` a call, so the space
            // before this bracket is a part of the meaning.
            let is_index = token.kind == TokenKind::PunctuationSquareLeft
                && position > 0
                && text[position - 1].end == token.start
                && ends_value(text[position - 1].kind);
            shape.push_str(if is_index { "" } else { " " });
            shape.push_str(&token.raw);
        }
    }
    for child in &node.children {
        write_tree(child, tokens, shape);
    }
    if complete {
        shape.push(')');
    }
}

fn ends_value(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::IdentifierLower
            | TokenKind::IdentifierUpper
            | TokenKind::LiteralString
            | TokenKind::LiteralTemplate
            | TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight
    )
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
fn only_long_tuple_pipelines_break() {
    let source = "let x = (ints.formatRadix 16 255 |> renderFormatted, input |> normalizeWhitespace |> removeTrailingWhitespace |> splitIntoLines |> countLines, floats.fromInt 42 |> floats.format)\n";
    assert!(tree(source).is_some());
    assert_stable(source);
    for width in WIDTHS {
        let output = format(source, width);
        assert!(
            output.contains("ints.formatRadix 16 255 |> renderFormatted,"),
            "{output}"
        );
        assert!(
            output.contains("floats.fromInt 42 |> floats.format"),
            "{output}"
        );
        assert_eq!(
            output
                .lines()
                .filter(|line| line.trim_start().starts_with("|>"))
                .count(),
            4,
            "{output}"
        );
        assert!(
            output.lines().all(|line| line.chars().count() <= width),
            "{output}"
        );
    }
}

#[test]
fn short_array_pipelines_keep_item_breaks() {
    let source = "fn f x: Int -> Int = [filter isReady |> floats.format |> countLines, (normalizeWhitespace |> countLines), 1]\n";
    assert!(tree(source).is_some());
    assert_stable(source);
    assert_eq!(format(source, 88), "fn f x: Int -> Int = [\n  filter isReady |> floats.format |> countLines,\n  (normalizeWhitespace |> countLines),\n  1\n]\n");
}

#[test]
fn wraps_collection_pipelines() {
    let chain =
        "input |> normalizeWhitespace |> removeTrailingWhitespace |> splitIntoLines |> countLines";
    let comprehension = format!("let x = [{chain} | input <- inputs, valid input]\n");
    assert!(tree(&comprehension).is_some());
    assert_stable(&comprehension);
    for value in [
        format!("[{chain}]"),
        format!("`[{chain}]"),
        format!("`[{chain} |> render, 1]"),
        format!("{{ data: {chain} }}"),
        format!("[a |> f, {chain}, b |> g]"),
        format!("{{ first: a |> f, data: {chain}, last: b |> g }}"),
    ] {
        let source = format!("let x = {value}\n");
        assert!(tree(&source).is_some());
        assert_stable(&source);
        for width in WIDTHS {
            let output = format(&source, width);
            assert!(
                output.lines().all(|line| line.chars().count() <= width),
                "{output}"
            );
            let steps: Vec<_> = output
                .lines()
                .filter(|line| line.trim_start().starts_with("|>"))
                .map(|line| line.len() - line.trim_start().len())
                .collect();
            assert_eq!(
                steps.len(),
                if value.contains(" |> render") { 5 } else { 4 },
                "{output}"
            );
            assert!(steps.iter().all(|col| *col == steps[0]), "{output}");
            if value.contains("a |> f") {
                assert!(
                    output.contains("a |> f,") && output.contains("b |> g"),
                    "{output}"
                );
            }
        }
    }
}

#[test]
fn wraps_parenthesized_pipelines() {
    let chain =
        "input |> normalizeWhitespace |> removeTrailingWhitespace |> splitIntoLines |> countLines";
    for prefix in ["let x = ", "let x = consume "] {
        let source = format!("{prefix}({chain})\n");
        assert!(tree(&source).is_some());
        assert_stable(&source);
        for width in WIDTHS {
            let output = format(&source, width);
            assert!(
                output.lines().all(|line| line.chars().count() <= width),
                "{output}"
            );
            let steps: Vec<_> = output
                .lines()
                .filter(|line| line.trim_start().starts_with("|>"))
                .map(|line| line.len() - line.trim_start().len())
                .collect();
            assert_eq!(steps.len(), 4, "{output}");
            assert!(steps.iter().all(|col| *col == steps[0]), "{output}");
            assert_eq!(format(&source.replace(" |> ", "\n    |> "), width), output);
        }
    }
    let short = "let x = consume (input |> f |> g)\n";
    assert_eq!(format(short, 88), short);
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
  let r = boxed $ do {
    first;
    second xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx
  }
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
fn what_follows_a_split_block_stays_on_its_closing_line() {
    for (source, expected) in [
        (
            "fn pick a: Int -> Int = {
  if a == 0 then { let b = aaaaaaaaaaaaaaaaaaaaaaaaaaa; bbbbbbbbbbbbbbbbbbbbbbbbb b } else cccccccccccccccccc
}
",
            "fn pick a: Int -> Int = {
  if a == 0 then {
    let b = aaaaaaaaaaaaaaaaaaaaaaaaaaa;
    bbbbbbbbbbbbbbbbbbbbbbbbb b
  } else cccccccccccccccccc
}
",
        ),
        // On a line of its own the argument would start another item.
        (
            "fn pick a: Int -> Int = match a {
  0 -> boxed { let b = aaaaaaaaaaaaaaaaaaaaaaaaaaa; bbbbbbbbbbbbbbbbbbbbbbbbb b } cccccccccccccccccc
  _ -> 1
}
",
            "fn pick a: Int -> Int = match a {
  0 -> boxed {
    let b = aaaaaaaaaaaaaaaaaaaaaaaaaaa;
    bbbbbbbbbbbbbbbbbbbbbbbbb b
  } cccccccccccccccccc
  _ -> 1
}
",
        ),
        (
            "fn pick a: Int -> Int = {
  let c = { let b = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa; bbbbbbbbbbbbbbbbbbbbbbbbb b }; cccccccccccccccccc c
}
",
            "fn pick a: Int -> Int = {
  let c = {
    let b = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa;
    bbbbbbbbbbbbbbbbbbbbbbbbb b
  };
  cccccccccccccccccc c
}
",
        ),
    ] {
        assert_eq!(format(source, 88), expected);
        assert_stable(source);
    }
}

#[test]
fn inline_match_arms_after_a_split_arm_keep_the_indent_of_the_first() {
    let source = "fn pick a: Int -> Int = match a {
  0 -> do { firstStep aaaaaaaaaaaaaaaaaa; secondStep bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb |> effects.mapError showTheFailure }; _ -> do { third; fourth }
}
";
    assert_eq!(
        format(source, 88),
        "fn pick a: Int -> Int = match a {
  0 -> do {
    firstStep aaaaaaaaaaaaaaaaaa;
    secondStep bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb |> effects.mapError showTheFailure
  };
  _ -> do {
    third;
    fourth
  }
}
"
    );
    assert_stable(source);
}

#[test]
fn what_follows_an_inline_block_settles_at_every_width() {
    let blocks = [
        "{ let b = 1; second value }",
        "do { first; second value }",
        "match b { 0 -> first; _ -> second value }",
        "{ let b = { let c = 2; c }; b }",
    ];
    let shapes = [
        "if a == 0 then @ else other value",
        "if a == 0 then @ else if a == 1 then @ else other",
        "@ |> other value",
        "@ + other value",
        "boxed @ other",
        "{ let c = @; other c }",
        "match a { 0 -> @; 1 -> one; _ -> @ }",
    ];
    let contexts = [
        ("let r = ", "\n"),
        ("fn pick a: Int -> Int = {\n  let r = ", "; r\n}\n"),
        (
            "fn pick a: Int -> Int = match a {\n  0 -> ",
            "; 1 -> do { third; fourth }; _ -> { let z = 1; z }\n}\n",
        ),
        ("let r = do {\n  x <- ", "; other x\n}\n"),
    ];
    for shape in shapes {
        for block in blocks {
            for (before, after) in contexts {
                let source = format!("{before}{}{after}", shape.replace('@', block));
                assert!(tree(&source).is_some(), "invalid source:\n{source}");
                let longest = source.lines().map(str::len).max().unwrap_or_default();
                for width in (20..=longest + 2).step_by(3) {
                    if let Some(problem) = problem(&source, width) {
                        panic!("{problem}");
                    }
                }
            }
        }
    }
}

/// A line break before the bracket of an index would make it an argument.
#[test]
fn an_index_stays_on_the_line_of_its_value() {
    assert_eq!(
        format(
            "fn probe values: Array<Int> -> Array<String> = [show values[0], show values[9007199254740991]]\n",
            32
        ),
        "\
fn probe values: Array<Int>
  -> Array<String> =
  [
    show values[0],
    show values[9007199254740991]
  ]
"
    );
    for expression in [
        "[show values[0], show values[9007199254740991]]",
        "(show values[9007199254740991], 1)",
        "[combine values[firstPosition] values[secondPosition], combine (make ())[0] other[1][2]]",
        "[combine [firstPosition, secondPosition] [thirdPosition], combine values [fourthPosition]]",
        "wrap (combine values[firstPosition] values[secondPosition]) [other[thirdPosition]]",
    ] {
        let source = format!("fn probe values: Array<Int> -> Out = {expression}\n");
        for width in 20..=100 {
            if let Some(problem) = problem(&source, width) {
                panic!("{problem}");
            }
        }
    }
}

#[test]
fn official_indexes_keep_their_tree_at_narrow_widths() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for name in ["array-index.ssrg", "array-index-defect.ssrg"] {
        let path = root.join("examples/spec/fixtures/rust-backend").join(name);
        let source = fs::read_to_string(&path).expect("readable source");
        let before = tree(&source);
        assert!(before.is_some(), "{name} has syntax errors");
        for width in 20..48 {
            let text = format(&source, width);
            assert_eq!(tree(&text), before, "{name} at width {width}:\n{text}");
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
  fn render value: Mode -> String = match value {
    Compact -> \"compact\"
    Wide -> \"wide\"
  }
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

#[test]
fn a_group_around_a_block_settles_at_every_width() {
    for source in [
        "let xs = suite \"name\" [case \"one\" (match y {\n  A -> 1\n  B -> 2\n}), case \"two\" (f 2)]\n",
        "let xs = [Point { x: 1, act: \\a -> do {\n  b <- c\n  d (e, f)\n} }, `[1, 2], (3, 4)]\n",
        "let xs = [do { first; second value }, { head: 1, tail: do { third; fourth } }]\n",
        "fn f a: Int -> Int = {\n  let r = [g a, match a {\n    0 -> [1, do { b; c }]\n    _ -> [2]\n  }]\n  r\n}\n",
    ] {
        assert!(tree(source).is_some(), "invalid source:\n{source}");
        for width in 20..=100 {
            if let Some(problem) = problem(source, width) {
                panic!("{problem}");
            }
        }
    }
}

#[test]
fn a_match_arm_that_ends_in_a_function_literal_settles_at_every_width() {
    let source = "fn choose ok: Bool -> value: Maybe<Int> -> (Int -> Int) = match value {\n  Just v -> \\x -> x + v\n  Nothing -> if ok then longFunctionName 1000000 else \\input -> longFunctionName input 2000000\n}\n";
    for width in 20..=100 {
        if let Some(problem) = problem(source, width) {
            panic!("{problem}");
        }
    }
}

#[test]
fn joining_a_result_preserves_the_tree_across_widths() {
    for source in [
        "fn f x: Int -> Int = { x +\n1 }\n",
        "effect fn f x: Int -> Int = do { x +\n1 }\n",
        "fn f x: Int -> Int = { let y = x\n y + 1 }\n",
        "fn f x: Int -> Int = { x + 1 // result\n}\n",
    ] {
        assert!(tree(source).is_some());
        for width in 15..=88 {
            if let Some(problem) = problem(source, width) {
                panic!("{source}: {problem}");
            }
        }
    }
}

#[test]
fn for_body_joins_only_breaks_inside_the_result() {
    for (input, expected) in [
        ("xs { x +\n1 }", "xs { x + 1 }"),
        ("xs { g (\nx + 1) }", "xs { g (x + 1) }"),
        (
            "({ values: xs }).values { x +\n1 }",
            "({ values: xs }).values { x + 1 }",
        ),
        (
            "(for y <- xs { y }) { x +\n1 }",
            "(for y <- xs { y }) { x + 1 }",
        ),
        ("xs {\nx }", "xs {\n  x\n}"),
        ("xs { x\n}", "xs {\n  x\n}"),
        ("xs { x // c\n}", "xs {\n  x // c\n}"),
        ("xs { let y = x\ny + 1 }", "xs {\n  let y = x\n  y + 1\n}"),
        (
            "xs { { let y = x\ny } }",
            "xs {\n  {\n    let y = x\n    y\n  }\n}",
        ),
    ] {
        let prefix = "fn f xs: Array<Int> -> Array<Int> = for x <- ";
        let source = format!("{prefix}{input}\n");
        assert!(tree(&source).is_some(), "{source}");
        assert_eq!(format(&source, 88), format!("{prefix}{expected}\n"));
        assert_stable(&source);
    }
    let long = format!(
        "fn f xs: Array<Int> -> Array<Int> = for x <- xs {{ g [x,\n{}1] }}\n",
        "x, ".repeat(30)
    );
    assert!(tree(&long).is_some());
    let output = format(&long, 88);
    assert!(
        output.contains("xs {\n") && output.ends_with("\n}\n"),
        "{output}"
    );
    assert_stable(&long);
}

#[test]
fn parenthesized_rhs_accounts_for_continuation_indent() {
    for width in WIDTHS {
        for length in width - 3..=width + 1 {
            let a = "a".repeat(width / 2 - 4);
            let b = "b".repeat(length - a.len() - 8);
            let render = "r".repeat(length - "(input |> normalize |> )".len());
            for rhs in [
                format!(r#"("{a}", "{b}")"#),
                format!("(input |> normalize |> {render})"),
            ] {
                assert_eq!(rhs.len(), length);
                let source = format!("let pair = {rhs}\n");
                let output = format(&source, width);
                assert!(output.lines().all(|line| line.len() <= width), "{output}");
                if length + 2 <= width {
                    assert_eq!(output, format!("let pair =\n  {rhs}\n"));
                }
                assert!(tree(&source).is_some());
                assert_eq!(tree(&source), tree(&output), "{output}");
                assert_eq!(format(&output, width), output);
            }
        }
    }
}
