use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use seseragi_syntax::{extract_document_comments, DocumentComment};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Check,
    Run,
    CompileFail { code: String },
}

impl Mode {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Check => "check".to_owned(),
            Self::Run => "run".to_owned(),
            Self::CompileFail { code } => format!("compile_fail {code}"),
        }
    }
}

/// A code block of a document comment that `seseragi doc --test` tests.
#[derive(Clone, Debug)]
pub(super) struct Block {
    pub(super) declaration: String,
    /// Counts the blocks of one name in a module, from 1.
    pub(super) ordinal: usize,
    pub(super) mode: Mode,
    pub(super) source: String,
    pub(super) expected_stdout: Option<String>,
    /// Where each part of `source` starts, there and in the module.
    parts: Vec<(usize, usize)>,
}

impl Block {
    pub(super) fn original_offset(&self, offset: usize) -> usize {
        let part = self.parts.partition_point(|(start, _)| *start <= offset);
        let (start, original) = self.parts[part.saturating_sub(1)];
        original + offset.saturating_sub(start)
    }
}

pub(super) const UNKNOWN_KIND: &str = "this code block is not tested; \
     write `seseragi`, `seseragi run`, `seseragi compile_fail SES-T####` with a code, or `seseragi no_test`";

pub(super) fn options() -> Options {
    Options::ENABLE_TABLES
}

enum Kind {
    Test(Mode),
    NoTest,
    Unknown,
}

/// The kind of a block marked `seseragi`. None for other languages.
fn kind(info: &str) -> Option<Kind> {
    let words = info.split_whitespace().collect::<Vec<_>>();
    let (&"seseragi", rest) = words.split_first()? else {
        return None;
    };
    Some(match rest {
        [] => Kind::Test(Mode::Check),
        ["run"] => Kind::Test(Mode::Run),
        ["no_test"] => Kind::NoTest,
        ["compile_fail", code] => Kind::Test(Mode::CompileFail {
            code: (*code).to_owned(),
        }),
        _ => Kind::Unknown,
    })
}

pub(super) fn extract(path: &str, source: &str) -> Vec<Block> {
    let mut ordinals = BTreeMap::<String, usize>::new();
    let mut blocks = Vec::new();
    for comment in extract_document_comments(path, source).comments {
        for (kind, offset, text, parts) in fences(&comment) {
            let Kind::Test(mode) = kind else {
                continue;
            };
            let ordinal = ordinals
                .entry(comment.declaration_name.clone())
                .or_default();
            *ordinal += 1;
            blocks.push(Block {
                declaration: comment.declaration_name.clone(),
                ordinal: *ordinal,
                expected_stdout: matches!(mode, Mode::Run).then(|| expected_stdout(&text)),
                mode,
                source: text,
                parts: if parts.is_empty() {
                    vec![(0, offset)]
                } else {
                    parts
                },
            });
        }
    }
    blocks
}

/// The ranges in the module of the `seseragi` blocks whose kind has a mistake,
/// so that no test runs.
pub(super) fn unknown_kinds(comment: &DocumentComment) -> Vec<usize> {
    fences(comment)
        .into_iter()
        .filter(|(kind, ..)| matches!(kind, Kind::Unknown))
        .map(|(_, offset, ..)| offset)
        .collect()
}

type Fence = (Kind, usize, String, Vec<(usize, usize)>);

fn fences(comment: &DocumentComment) -> Vec<Fence> {
    let mut found = Vec::new();
    let mut open: Option<Fence> = None;
    for (event, range) in Parser::new_ext(&comment.markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                open = kind(&info).map(|kind| {
                    let offset = comment.original_offset(range.start);
                    (kind, offset, String::new(), Vec::new())
                });
            }
            Event::Text(text) => {
                if let Some((_, _, source, parts)) = &mut open {
                    // One event can hold several lines, and each line of the
                    // module starts with its own `///`.
                    let mut start = range.start;
                    for line in text.split_inclusive('\n') {
                        parts.push((source.len(), comment.original_offset(start)));
                        source.push_str(line);
                        start += line.len();
                    }
                }
            }
            Event::End(TagEnd::CodeBlock) => found.extend(open.take()),
            _ => {}
        }
    }
    found
}

fn expected_stdout(source: &str) -> String {
    source
        .lines()
        .skip_while(|line| line.trim() != "// Expected stdout:")
        .skip(1)
        .map_while(|line| line.trim_start().strip_prefix("//"))
        .map(|line| format!("{}\n", line.strip_prefix(' ').unwrap_or(line)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(source: &str) -> Vec<(String, usize, String)> {
        extract("api.ssrg", source)
            .into_iter()
            .map(|block| (block.declaration, block.ordinal, block.mode.label()))
            .collect()
    }

    #[test]
    fn maps_each_line_of_a_block_to_the_module() {
        let source = concat!(
            "//! ```seseragi\n//! let first: Int = 1\n//! ```\n",
            "/// - item\n///\n///   ~~~~seseragi\n///   let second: Int = 1\n",
            "///   let third = \"あ\"\n///   ~~~~\n",
            "///\n/// > ```seseragi compile_fail SES-T0101\n/// > let fourth: Int = 1\n/// > ```\n",
            "pub let value = 1\n",
        );
        let blocks = extract("api.ssrg", source);
        assert_eq!(
            found(source),
            [
                ("<module>".to_owned(), 1, "check".to_owned()),
                ("value".to_owned(), 1, "check".to_owned()),
                ("value".to_owned(), 2, "compile_fail SES-T0101".to_owned()),
            ]
        );
        for (block, name) in [(0, "first"), (1, "second"), (1, "third"), (2, "fourth")] {
            let block = &blocks[block];
            let offset = block.original_offset(block.source.find(name).unwrap());
            assert_eq!(&source[offset..offset + name.len()], name);
        }
    }

    #[test]
    fn counts_the_blocks_of_one_name_across_declarations() {
        let block = "/// ```seseragi\n/// let a: Int = 1\n/// ```\n";
        let source = format!(
            "pub struct Box {{ value: Int }}\n{block}impl Box {{}}\n{block}impl Box {{}}\n"
        );
        assert_eq!(
            found(&source),
            [
                ("<impl Box>".to_owned(), 1, "check".to_owned()),
                ("<impl Box>".to_owned(), 2, "check".to_owned()),
            ]
        );
    }

    #[test]
    fn a_mistaken_kind_is_reported_and_not_tested() {
        let source = concat!(
            "/// ```seseragi rnu\n/// a\n/// ```\n/// ```seseragi compile_fail\n/// b\n/// ```\n",
            "/// ```seseragi no_test\n/// c\n/// ```\n/// ```ts\n/// d\n/// ```\n",
            "/// ````text\n/// ```seseragi\n/// e\n/// ```\n/// ````\n",
            "pub let value = 1\n/// ```seseragi\n/// f\n/// ```\n\npub let other = 2\n",
        );
        assert_eq!(found(source), []);
        let comments = extract_document_comments("api.ssrg", source).comments;
        let lines = unknown_kinds(&comments[0])
            .into_iter()
            .map(|offset| source[offset..].lines().next().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(lines, ["```seseragi rnu", "```seseragi compile_fail"]);
    }

    #[test]
    fn reads_the_expected_output_up_to_the_first_other_line() {
        let source = "run\n// Expected stdout:\n// a\n//\n//  b\nend\n";
        assert_eq!(expected_stdout(source), "a\n\n b\n");
        assert_eq!(expected_stdout("run\n"), "");
    }
}
