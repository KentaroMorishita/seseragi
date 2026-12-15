//! Formats the official sources with a comment at the end of their lines.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use seseragi_formatter::format_cst;
use seseragi_syntax::{lex, parse_cst_from_tokens, TokenKind};

/// The formatted text, or `None` when the source has syntax errors.
fn format(source: &str) -> Option<String> {
    let tokens = lex("main.ssrg", source);
    let cst = parse_cst_from_tokens(tokens.clone());
    (cst.errors.is_empty() && cst.missing.is_empty()).then(|| format_cst(&tokens, &cst).text)
}

fn non_trivia(source: &str) -> Vec<String> {
    lex("main.ssrg", source)
        .tokens
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaSpace | TokenKind::TriviaNewline | TokenKind::Eof
            )
        })
        .map(|token| token.raw.trim_end().to_owned())
        .collect()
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

/// Appends a comment to every line whose number `selects` accepts.
fn with_trailing_comments(source: &str, selects: impl Fn(usize) -> bool) -> String {
    source
        .lines()
        .enumerate()
        .map(|(number, line)| {
            let has_code = !line.trim().is_empty();
            // Multi-line literals would absorb the comment into their text.
            let unsafe_line = line.contains('`') || line.contains("\"\"\"") || line.contains("//");
            if has_code && !unsafe_line && selects(number) {
                format!("{line} // c{number}\n")
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

/// Why formatting `commented` a second time is not a no-op, if it is not.
fn second_pass_problem(commented: &str) -> Option<String> {
    let first = format(commented)?;
    if non_trivia(&first) != non_trivia(commented) {
        return Some("the first pass changed a token or a comment".to_owned());
    }
    let Some(second) = format(&first) else {
        return Some("the first pass produced a syntax error".to_owned());
    };
    let line = first
        .lines()
        .zip(second.lines())
        .position(|(before, after)| before != after);
    (first != second).then(|| {
        let around = |text: &str| {
            let start = line.unwrap_or_default().saturating_sub(2);
            let lines: Vec<_> = text.lines().skip(start).take(5).collect();
            lines.join("\n")
        };
        format!(
            "--- first pass\n{}\n--- second pass\n{}",
            around(&first),
            around(&second)
        )
    })
}

#[test]
fn official_sources_with_trailing_comments_converge_in_one_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    collect_sources(&root.join("examples"), &mut sources);
    collect_sources(&root.join("apps"), &mut sources);
    sources.sort();
    assert!(sources.len() > 1000, "only {} sources", sources.len());

    let workers = thread::available_parallelism().map_or(1, usize::from);
    let problems: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = sources
            .chunks(sources.len().div_ceil(workers))
            .map(|chunk| scope.spawn(move || chunk.iter().flat_map(|path| check(path)).collect()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| -> Vec<String> { handle.join().expect("worker") })
            .collect()
    });
    assert!(
        problems.is_empty(),
        "{} sources changed on the second pass:\n{}",
        problems.len(),
        problems[..problems.len().min(20)].join("\n\n"),
    );
}

/// Checks one source with a comment on every line and on every other line, so
/// that lines with and without a comment also meet.
fn check(path: &Path) -> Vec<String> {
    let source = fs::read_to_string(path).expect("readable source");
    if format(&source).is_none() {
        return Vec::new();
    }
    [1, 2]
        .into_iter()
        .filter_map(|step| {
            let commented = with_trailing_comments(&source, |number| number % step == 0);
            let problem = second_pass_problem(&commented)?;
            Some(format!("{} (every {step}):\n{problem}", path.display()))
        })
        .collect()
}
