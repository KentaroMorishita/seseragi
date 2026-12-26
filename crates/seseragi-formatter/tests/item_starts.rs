//! Lines that start an item are never joined to the line before them.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
};

use seseragi_formatter::{format_cst_with_options, FormatOptions};
use seseragi_syntax::{lex, parse_cst_from_tokens, CstNode};

/// The formatted source with the kinds of its syntax tree, or `None` when the
/// source has a syntax error.
fn format_with_shape(source: &str) -> Option<(String, Vec<String>)> {
    fn collect(node: &CstNode, depth: usize, shape: &mut Vec<String>) {
        if node.kind.starts_with("complete") {
            shape.push(format!("{depth} {}", node.kind));
        }
        for child in &node.children {
            collect(child, depth + 1, shape);
        }
    }

    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    if !cst.errors.is_empty() || !cst.missing.is_empty() {
        return None;
    }
    let mut shape = Vec::new();
    collect(&cst.root, 0, &mut shape);
    let text = format_cst_with_options(&tokens, &cst, FormatOptions::new(88)).text;
    Some((text, shape))
}

#[track_caller]
fn assert_format(source: &str, expected: &str) {
    let (text, shape) = format_with_shape(source).expect("valid source");
    assert_eq!(text, expected);
    let (again, formatted_shape) = format_with_shape(&text).expect("valid formatted source");
    assert_eq!(again, expected);
    assert_eq!(formatted_shape, shape);
}

#[test]
fn a_statement_after_a_shallow_closing_brace_keeps_its_line() {
    assert_format(
        "fn twice a: Int -> Int = {
  let b = {
    let c = a + 1
c }
  b * 2
}
",
        "fn twice a: Int -> Int = {
  let b = {
    let c = a + 1
    c
  }
  b * 2
}
",
    );
}

#[test]
fn an_argument_on_a_deeper_line_still_continues_the_application() {
    assert_format(
        "let total =\n  add\n    1\n    2\n",
        "let total = add 1 2\n",
    );
}

#[test]
fn members_stay_apart_whatever_their_indent() {
    assert_format(
        "trait PairOps<A> {
  fn first pair: A -> A
      deprecated \"Use first\" since \"0.4.1\"
  fn second pair: A -> A
}

foreign \"typescript\" from \"host\" {
  pure fn legacy value: Int -> Int
      namespace nested = \"Nested\" {
    pure fn size value: Int -> Int
  }
}
",
        "trait PairOps<A> {
  fn first pair: A -> A
  deprecated \"Use first\" since \"0.4.1\"
  fn second pair: A -> A
}

foreign \"typescript\" from \"host\" {
  pure fn legacy value: Int -> Int
  namespace nested = \"Nested\" {
    pure fn size value: Int -> Int
  }
}
",
    );
}

#[test]
fn a_deprecation_clause_stays_with_its_member() {
    let source = "struct S { a: Int }

impl S {
  pub deprecated \"Use h\"
  fn f self: S -> Int = self.a

  pub fn h self: S -> Int = self.a

  deprecated \"Use h\" since \"0.2\" // soon
  fn k self: S -> Int = self.a

  pub deprecated \"Use h\" // c
  // Kept for old callers.
  fn m self: S -> Int = self.a
}
";
    assert_format(source, source);
    assert_format(&source.replace("self.a\n\n", "self.a\n"), source);
}

#[test]
fn a_comment_inside_the_head_of_a_foreign_member_keeps_its_line() {
    let source = "foreign \"typescript\" from \"analytics\" {
  pure fn size name: String -> Int
  namespace // counters
    metrics = \"Metrics\" {
      task fn count values: Array<Float> -> Float
    }
  opaque // c
    type Handle
  pure // c
    fn other name: String -> Int
  deprecated // c
  \"Use other\"
  pure fn old name: String -> Int
  pure constructor // c
    fn make name: String -> Handle
}
";
    assert_format(source, source);
}

#[test]
fn a_comment_after_the_opening_angle_keeps_type_arguments() {
    let source = "pub fn probe -> Int = ready< // first
  Int> LocalUnit
";
    assert_format(source, source);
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

/// Gives every third line another indent. Lines of template literals keep
/// theirs, which is part of their text.
fn disturb_indents(source: &str) -> String {
    source
        .lines()
        .enumerate()
        .map(|(number, line)| {
            if number % 3 == 0 && !line.contains('`') && !line.contains("\"\"\"") {
                format!("{}{}\n", " ".repeat(number * 5 % 9), line.trim_start())
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

#[test]
fn official_sources_keep_their_tree_whatever_their_indents() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    collect_sources(&root.join("examples"), &mut sources);
    collect_sources(&root.join("apps"), &mut sources);
    sources.sort();

    let workers = thread::available_parallelism().map_or(1, usize::from);
    let results: Vec<Result<(), String>> = thread::scope(|scope| {
        let handles: Vec<_> = sources
            .chunks(sources.len().div_ceil(workers))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .filter_map(|path| {
                            let source = fs::read_to_string(path).expect("readable source");
                            let (_, written) = format_with_shape(&source)?;
                            let disturbed = disturb_indents(&source);
                            // An indent can also decide what the source means.
                            let (text, shape) = format_with_shape(&disturbed)
                                .filter(|(_, shape)| *shape == written)?;
                            let formatted = format_with_shape(&text).map(|(_, shape)| shape);
                            Some(if formatted == Some(shape) {
                                Ok(())
                            } else {
                                Err(format!("{}:\n{text}", path.display()))
                            })
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("worker"))
            .collect()
    });
    assert!(results.len() > 1000, "only {} sources", results.len());
    let problems: Vec<_> = results.into_iter().filter_map(Result::err).collect();
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems[..problems.len().min(5)].join("\n\n"),
    );
}
