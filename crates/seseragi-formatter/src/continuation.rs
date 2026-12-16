//! The indent of lines that continue an item after a `//` comment.
//!
//! A comment ends its line, so the rest of the item starts another logical
//! line. That line sits one level past the line the item starts on, or past
//! the `then` or `else` branch it continues. Items without a comment of their
//! own are never touched.

use std::collections::{HashMap, HashSet};

use seseragi_syntax::{CstArtifact, CstNode, Token, TokenKind};

use super::layout::{is_code, Delimiters};

/// Where a token was written.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    /// The indent of the physical line holding the token.
    pub indent: usize,
    /// Whether the token is the first one on that line.
    pub starts_line: bool,
}

/// The indent of a continuation line, and the indents `else` takes for the
/// conditionals whose `else` is still to come, innermost last.
pub(super) struct Continuation {
    pub indent: usize,
    pub else_indents: Vec<usize>,
}

pub(super) struct Continuations {
    /// The first token of the item each token continues. Only set from the
    /// first comment directly inside the item to the item's last token.
    item_starts: Vec<Option<usize>>,
    /// `else` tokens with a comment between them and their `then`.
    separated_else: HashSet<usize>,
    /// The first tokens of declarations, members, match arms, and the items
    /// of blocks, and those of the deprecation clauses before them.
    starts: HashSet<usize>,
}

impl Continuations {
    /// `member_starts` are the first tokens of the members the syntax tree has
    /// no node for, each with the closing brace of the body around it.
    pub fn new(
        cst: &CstArtifact,
        tokens: &[Token],
        angles: &HashSet<usize>,
        delimiters: &Delimiters,
        member_starts: &[(usize, usize)],
    ) -> Self {
        let mut items = Vec::new();
        let mut starts: HashSet<_> = member_starts.iter().map(|(start, _)| *start).collect();
        collect_items(&cst.root, None, tokens, delimiters, &mut items, &mut starts);
        collect_elements(tokens, angles, delimiters, &mut items);
        for (position, (start, body_end)) in member_starts.iter().copied().enumerate() {
            let end = member_starts
                .get(position + 1)
                .map_or(body_end, |(next, _)| body_end.min(*next));
            items.extend(item(start, end, tokens));
        }
        // Enclosing items come first, so that an inner item overrides them.
        items.sort_by_key(|(start, last)| (*start, std::cmp::Reverse(*last)));

        let mut item_starts = vec![None; tokens.len()];
        for (start, last) in items {
            let mut commented = false;
            for index in start..=last {
                let direct = delimiters.enclosing(index) == delimiters.enclosing(start);
                commented |= direct && tokens[index].kind == TokenKind::TriviaComment;
                item_starts[index] = (commented && direct).then_some(start);
            }
        }
        let separated_else = separated_else(tokens, delimiters)
            .into_iter()
            .filter(|index| item_starts[*index].is_some())
            .collect();
        Self {
            item_starts,
            separated_else,
            starts,
        }
    }

    /// Whether `index` continues an item after one of the item's comments.
    pub fn continues_item(&self, index: usize) -> bool {
        self.item_starts[index].is_some()
    }

    /// Whether `index` starts an item, so that it never continues the line
    /// before it, however the source indents the two.
    pub fn starts_item(&self, index: usize) -> bool {
        self.starts.contains(&index)
    }

    /// Whether `index` is an `else` that a comment keeps off the line of its
    /// `then`, so that it starts a line of its own.
    pub fn starts_else_line(&self, index: usize) -> bool {
        self.separated_else.contains(&index)
    }

    /// The indent of the logical line starting at `first`, or `None` when the
    /// line does not continue an item after a comment. `places` holds the
    /// tokens written so far.
    pub fn line(
        &self,
        first: usize,
        tokens: &[Token],
        delimiters: &Delimiters,
        places: &HashMap<usize, Place>,
    ) -> Option<Continuation> {
        let start = self.item_starts[first]?;
        // A comment on its own line takes the indent of the code it precedes.
        let code = (first..tokens.len()).find(|index| is_code(&tokens[*index]))?;
        if is_signature_clause(&tokens[code]) {
            return None;
        }
        // The indent of the line that a plain continuation is one level past.
        let mut anchor = places.get(&start)?.indent;
        let mut conditionals: Vec<Conditional> = Vec::new();
        let mut previous = None;
        for index in (start..first).filter(|index| {
            is_code(&tokens[*index]) && delimiters.enclosing(*index) == delimiters.enclosing(start)
        }) {
            let line = places
                .get(&index)
                .filter(|place| place.starts_line)
                .map(|place| place.indent);
            let begins_branch = previous.is_some_and(|previous: usize| {
                matches!(
                    tokens[previous].kind,
                    TokenKind::KeywordThen | TokenKind::KeywordElse
                )
            });
            match tokens[index].kind {
                TokenKind::KeywordIf => {
                    let outer = conditionals.last().map(|outer| outer.else_indent);
                    let chained = match previous.map(|previous| tokens[previous].kind) {
                        Some(TokenKind::KeywordElse) => outer,
                        Some(TokenKind::KeywordThen) => outer.map(|indent| indent + 1),
                        _ => None,
                    };
                    let else_indent = line.or(chained).unwrap_or(anchor + 1);
                    anchor = line.unwrap_or(anchor);
                    conditionals.push(Conditional {
                        else_indent,
                        anchor,
                        branch: Branch::Condition,
                    });
                }
                TokenKind::KeywordThen => {
                    if let Some(conditional) = conditionals.last_mut() {
                        conditional.branch = Branch::Then;
                        conditional.else_indent = line.unwrap_or(conditional.else_indent);
                        anchor = line.unwrap_or(anchor);
                    }
                }
                TokenKind::KeywordElse => {
                    if let Some(conditional) = matching_then(&mut conditionals) {
                        conditional.branch = Branch::Else;
                        conditional.else_indent = line.unwrap_or(conditional.else_indent);
                        anchor = line.unwrap_or(conditional.anchor);
                    }
                }
                _ if begins_branch => anchor = line.unwrap_or(anchor),
                _ => {}
            }
            previous = Some(index);
        }

        let follows_then =
            previous.is_some_and(|previous| tokens[previous].kind == TokenKind::KeywordThen);
        let indent = match tokens[code].kind {
            TokenKind::KeywordElse => matching_then(&mut conditionals)?.else_indent,
            _ if follows_then => conditionals.last()?.else_indent + 1,
            _ => anchor + 1,
        };
        if tokens[code].kind == TokenKind::KeywordThen {
            conditionals.last_mut()?.else_indent = indent;
        }
        let else_indents = conditionals
            .iter()
            .filter(|conditional| conditional.branch != Branch::Else)
            .map(|conditional| conditional.else_indent)
            .collect();
        Some(Continuation {
            indent,
            else_indents,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Branch {
    Condition,
    Then,
    Else,
}

struct Conditional {
    /// The indent of the line an `else` would start.
    else_indent: usize,
    /// The anchor to return to after the `then` branch.
    anchor: usize,
    branch: Branch,
}

/// Drops the conditionals that ended inside a `then` branch, and returns the
/// one whose `else` comes next.
fn matching_then(conditionals: &mut Vec<Conditional>) -> Option<&mut Conditional> {
    while conditionals
        .last()
        .is_some_and(|conditional| conditional.branch != Branch::Then)
    {
        conditionals.pop();
    }
    conditionals.last_mut()
}

/// Clauses that line up with the declaration they belong to.
fn is_signature_clause(token: &Token) -> bool {
    matches!(token.kind, TokenKind::KeywordWith | TokenKind::KeywordFails) || token.raw == "where"
}

/// The first and last token of the item written in `start..end`, without the
/// comments around it. A deprecation clause has a line of its own, and the
/// declaration after it starts the item.
fn item(start: usize, end: usize, tokens: &[Token]) -> Option<(usize, usize)> {
    let code: Vec<_> = (start..end)
        .filter(|index| is_code(&tokens[*index]))
        .collect();
    let last = *code.last()?;
    let mut skipped = 0;
    let raw = |position: usize| code.get(position).map(|index| tokens[*index].raw.as_str());
    let string = |position: usize| {
        code.get(position)
            .is_some_and(|index| tokens[*index].kind == TokenKind::LiteralString)
    };
    let clause = usize::from(raw(0) == Some("pub"));
    if raw(clause) == Some("deprecated") && string(clause + 1) {
        skipped = clause + 2;
        if raw(skipped) == Some("since") && string(skipped + 1) {
            skipped += 2;
        }
    }
    code.get(skipped).map(|first| (*first, last))
}

/// Collects declarations, members, match arms, and the items of blocks, with
/// the first token of each.
fn collect_items(
    node: &CstNode,
    parent: Option<&CstNode>,
    tokens: &[Token],
    delimiters: &Delimiters,
    items: &mut Vec<(usize, usize)>,
    starts: &mut HashSet<usize>,
) {
    let first_code =
        |node: &CstNode| (node.start_token..node.end_token).find(|index| is_code(&tokens[*index]));
    let is_item = match node.kind.as_str() {
        "complete-declaration"
        | "complete-member"
        | "complete-block-item"
        | "complete-do-item"
        | "complete-arm" => true,
        // The expression that ends a block has no item node around it.
        "complete-expression" => first_code(node)
            .and_then(|first| delimiters.enclosing(first))
            .is_some_and(|open| {
                tokens[open].kind == TokenKind::PunctuationBraceLeft
                    && parent
                        .and_then(first_code)
                        .is_some_and(|parent| parent <= open)
            }),
        _ => false,
    };
    if is_item {
        let item = item(node.start_token, node.end_token, tokens);
        starts.extend(first_code(node));
        starts.extend(item.map(|(start, _)| start));
        items.extend(item);
    }
    for child in &node.children {
        collect_items(child, Some(node), tokens, delimiters, items, starts);
    }
}

/// Collects what the commas of a parenthesis, an Array, a List, or a record
/// separate.
fn collect_elements(
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    items: &mut Vec<(usize, usize)>,
) {
    for open in (0..tokens.len()).filter(|index| delimiters.joinable_open(*index)) {
        let Some(close) = delimiters.matching(open) else {
            continue;
        };
        let mut start = open + 1;
        let mut angle_depth = 0usize;
        for index in open + 1..close {
            if delimiters.enclosing(index) != Some(open) {
                continue;
            }
            if angles.contains(&index) {
                if tokens[index].raw == "<" {
                    angle_depth += 1;
                } else {
                    angle_depth = angle_depth.saturating_sub(1);
                }
            } else if angle_depth == 0 && tokens[index].kind == TokenKind::PunctuationComma {
                items.extend(item(start, index, tokens));
                start = index + 1;
            }
        }
        items.extend(item(start, close, tokens));
    }
}

/// The `else` tokens with a comment directly between them and their `then`.
fn separated_else(tokens: &[Token], delimiters: &Delimiters) -> HashSet<usize> {
    let mut separated = HashSet::new();
    // Each `then` still without its `else`, with the delimiter around it and
    // whether a comment followed.
    let mut branches: Vec<(Option<usize>, bool)> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let enclosing = delimiters.enclosing(index);
        match token.kind {
            TokenKind::KeywordThen => branches.push((enclosing, false)),
            TokenKind::TriviaComment => {
                for (around, commented) in &mut branches {
                    *commented |= *around == enclosing;
                }
            }
            TokenKind::KeywordElse => {
                if let Some((_, true)) = branches.pop() {
                    separated.insert(index);
                }
            }
            _ => {}
        }
    }
    separated
}
