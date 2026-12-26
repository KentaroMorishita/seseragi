use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use seseragi_driver::{format_module, format_module_range, FormatOptions};
use seseragi_runtime::DiagnosticFormat;
use seseragi_syntax::DiagnosticArtifact;

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};

mod ignore;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormatMode {
    Write,
    Check,
}

/// One input that could not be parsed, reported after every file was tried.
struct Failure {
    path: String,
    source: String,
    artifact: DiagnosticArtifact,
}

struct FormatOptionsCli {
    mode: FormatMode,
    diagnostic_format: DiagnosticFormat,
    /// `--stdin-file PATH`: read the source from standard input and name it
    /// PATH in diagnostics (12.19).
    stdin_file: Option<String>,
    /// `--range-start-byte` / `--range-end-byte`: 0-based, end-exclusive UTF-8
    /// byte offsets, always given together (12.19, 12.8).
    range: Option<std::ops::Range<usize>>,
}

pub(crate) fn format(arguments: &[String]) -> Result<i32, String> {
    let mut mode = FormatMode::Write;
    let mut diagnostic_format = None;
    let mut stdin_file = None;
    let mut range_start = None;
    let mut range_end = None;
    let mut paths = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "--check" if mode == FormatMode::Check => {
                return Err("--check may only be specified once".to_owned());
            }
            "--check" => mode = FormatMode::Check,
            "--diagnostic-format" => {
                if diagnostic_format.is_some() {
                    return Err("--diagnostic-format may only be specified once".to_owned());
                }
                index += 1;
                diagnostic_format = Some(match arguments.get(index).map(String::as_str) {
                    Some("text") => DiagnosticFormat::Text,
                    Some("json") => DiagnosticFormat::Json,
                    _ => return Err("--diagnostic-format requires text or json".to_owned()),
                });
            }
            "--stdin-file" => {
                if stdin_file.is_some() {
                    return Err("--stdin-file may only be specified once".to_owned());
                }
                index += 1;
                stdin_file = Some(
                    arguments
                        .get(index)
                        .filter(|value| !value.is_empty())
                        .ok_or("--stdin-file requires a path")?
                        .clone(),
                );
            }
            "--range-start-byte" | "--range-end-byte" => {
                let slot = if argument == "--range-start-byte" {
                    &mut range_start
                } else {
                    &mut range_end
                };
                if slot.is_some() {
                    return Err(format!("{argument} may only be specified once"));
                }
                index += 1;
                *slot = Some(
                    arguments
                        .get(index)
                        .and_then(|value| value.parse::<usize>().ok())
                        .ok_or_else(|| format!("{argument} requires a byte offset"))?,
                );
            }
            "-" => paths.push(argument.clone()),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown format option `{flag}`"));
            }
            _ => paths.push(argument.clone()),
        }
        index += 1;
    }
    let range = match (range_start, range_end) {
        (None, None) => None,
        (Some(start), Some(end)) if start <= end => Some(start..end),
        (Some(_), Some(_)) => {
            return Err("--range-start-byte must not be after --range-end-byte".to_owned())
        }
        _ => {
            return Err(
                "--range-start-byte and --range-end-byte must be specified together".to_owned(),
            )
        }
    };
    let options = FormatOptionsCli {
        mode,
        diagnostic_format: diagnostic_format.unwrap_or(DiagnosticFormat::Text),
        stdin_file,
        range,
    };
    if options.stdin_file.is_some() || paths.iter().any(|path| path == "-") {
        if !(paths.is_empty() && options.stdin_file.is_some())
            && !(paths.len() == 1 && options.stdin_file.is_none())
        {
            return Err(
                "format reads standard input only when `-` or --stdin-file is the only input"
                    .to_owned(),
            );
        }
        return format_stdin(&options);
    }
    let roots = if paths.is_empty() {
        let current = std::env::current_dir()
            .map_err(|error| format!("failed to read the current directory: {error}"))?;
        let package = crate::local_project::containing_package(&current).ok_or_else(|| {
            "format needs a path when the current directory is not inside a package".to_owned()
        })?;
        vec![package]
    } else {
        paths.into_iter().map(PathBuf::from).collect()
    };
    if options.range.is_some() && !(roots.len() == 1 && roots[0].is_file()) {
        return Err("a format range applies to exactly one source file".to_owned());
    }
    let files = collect_sources(&roots)?;
    let mut status = 0;
    let mut failures = Vec::new();
    for file in &files {
        status = status.max(format_file(file, &options, &mut failures));
    }
    report(&options, &failures)?;
    Ok(status)
}

fn report(options: &FormatOptionsCli, failures: &[Failure]) -> Result<(), String> {
    if failures.is_empty() {
        return Ok(());
    }
    let documents = failures
        .iter()
        .map(|failure| DiagnosticDocument {
            path: &failure.path,
            source: &failure.source,
            artifact: &failure.artifact,
        })
        .collect::<Vec<_>>();
    eprint!(
        "{}",
        render_diagnostics(options.diagnostic_format, &documents)?
    );
    Ok(())
}

/// The formatted text of `source`, or the parse diagnostics that stop it.
/// A range formats only the complete nodes it intersects (12.8).
fn formatted(
    name: &str,
    source: &str,
    range: Option<&std::ops::Range<usize>>,
) -> Result<Result<(String, bool), DiagnosticArtifact>, String> {
    let text = source
        .strip_prefix(seseragi_source::BYTE_ORDER_MARK)
        .unwrap_or(source);
    let Some(range) = range else {
        return Ok(format_module(name, text).map(|formatted| (formatted.text, formatted.changed)));
    };
    if range.end > source.len()
        || !source.is_char_boundary(range.start)
        || !source.is_char_boundary(range.end)
    {
        return Err(format!(
            "format range {}..{} is not on UTF-8 character boundaries of {name} ({} bytes)",
            range.start,
            range.end,
            source.len()
        ));
    }
    // The range counts the bytes of the file, which include the mark.
    let mark = source.len() - text.len();
    let range = range.start.saturating_sub(mark)..range.end.saturating_sub(mark);
    let source = text;
    let edits = format_module_range(name, source, range, FormatOptions::default());
    let mut text = source.to_owned();
    for edit in edits.iter().rev() {
        text.replace_range(edit.range.clone(), &edit.text);
    }
    let changed = text != source;
    Ok(Ok((text, changed)))
}

/// Collects `.ssrg` files from explicit files, directories and packages.
/// Directories skip generated and dependency folders and `.gitignore` entries.
fn collect_sources(roots: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for root in roots {
        let metadata = std::fs::metadata(root)
            .map_err(|error| format!("failed to read {}: {error}", root.display()))?;
        if metadata.is_dir() {
            let mut found = Vec::new();
            ignore::walk(root, &mut found)?;
            found.sort();
            files.extend(found);
        } else if root.extension().and_then(|extension| extension.to_str()) == Some("ssrg") {
            files.push(root.clone());
        } else {
            return Err(format!(
                "format expects .ssrg source files, directories or packages: {}",
                root.display()
            ));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    files.retain(|file| seen.insert(file.clone()));
    Ok(files)
}

/// Formats one file and returns its exit status: 0 done, 1 needs formatting
/// in check mode, 2 failed. Failures are reported and do not stop the run.
fn format_file(path: &Path, options: &FormatOptionsCli, failures: &mut Vec<Failure>) -> i32 {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("seseragi: failed to read {}: {error}", path.display());
            return 2;
        }
    };
    let source_name = path.to_string_lossy().into_owned();
    let marked = source.starts_with(seseragi_source::BYTE_ORDER_MARK);
    let result = formatted(&source_name, &source, options.range.as_ref());
    let source = seseragi_source::strip_byte_order_mark(source);
    let (text, changed) = match result {
        Ok(Ok(result)) => result,
        Ok(Err(artifact)) => {
            failures.push(Failure {
                path: source_name,
                source,
                artifact,
            });
            return 2;
        }
        Err(message) => {
            eprintln!("seseragi: {message}");
            return 2;
        }
    };
    match options.mode {
        FormatMode::Check if changed || marked => {
            eprintln!("{} is not canonically formatted", path.display());
            1
        }
        FormatMode::Write if changed || marked => match std::fs::write(path, text) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("seseragi: failed to write {}: {error}", path.display());
                2
            }
        },
        _ => 0,
    }
}

fn format_stdin(options: &FormatOptionsCli) -> Result<i32, String> {
    let mut source = String::new();
    std::io::stdin()
        .read_to_string(&mut source)
        .map_err(|error| format!("failed to read standard input: {error}"))?;
    let name = options.stdin_file.as_deref().unwrap_or("<stdin>");
    let marked = source.starts_with(seseragi_source::BYTE_ORDER_MARK);
    let result = formatted(name, &source, options.range.as_ref())?;
    let source = seseragi_source::strip_byte_order_mark(source);
    let (text, changed) = match result {
        Ok(result) => result,
        Err(artifact) => {
            report(
                options,
                &[Failure {
                    path: name.to_owned(),
                    source,
                    artifact,
                }],
            )?;
            return Ok(2);
        }
    };
    if options.mode == FormatMode::Check {
        if changed || marked {
            eprintln!("{name} is not canonically formatted");
            return Ok(1);
        }
        return Ok(0);
    }
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|error| format!("failed to write standard output: {error}"))?;
    Ok(0)
}
