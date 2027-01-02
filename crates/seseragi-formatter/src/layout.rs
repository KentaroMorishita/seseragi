use std::collections::{HashMap, HashSet, VecDeque};

use seseragi_syntax::{CstArtifact, CstNode, Token, TokenKind, TokenStream};

use super::continuation::{Continuations, Place};

pub(super) fn format_valid_module(
    tokens: &TokenStream,
    cst: &CstArtifact,
    line_width: usize,
) -> String {
    let source_lines = source_lines(&tokens.tokens, cst);
    let token_lines = token_line_map(&source_lines, tokens.tokens.len());
    let declaration_continuations = declaration_continuations(cst, &tokens.tokens);
    let mut do_items = vec![None; tokens.tokens.len()];
    collect_do_items(&cst.root, &mut do_items);
    let angles = angle_tokens(&tokens.tokens);
    let mut match_keywords = HashMap::new();
    collect_match_body_braces(&cst.root, &tokens.tokens, &mut match_keywords);
    let match_body_braces = match_keywords.keys().copied().collect();
    let declaration_starts: HashSet<usize> = cst
        .root
        .children
        .iter()
        .map(|declaration| declaration.start_token)
        .collect();
    let mut delimiters = Delimiters::new(
        &tokens.tokens,
        &angles,
        &match_body_braces,
        &declaration_starts,
    );
    let member_bodies = member_body_map(&tokens.tokens, &angles);
    let member_starts =
        foreign_member_starts(&source_lines, &tokens.tokens, &delimiters, &member_bodies);
    let continuations =
        Continuations::new(cst, &tokens.tokens, &angles, &delimiters, &member_starts);
    let read_lines = |delimiters: &Delimiters| {
        logical_lines(
            &source_lines,
            &tokens.tokens,
            delimiters,
            &angles,
            &member_bodies,
            &declaration_starts,
            &continuations,
        )
    };
    let mut statement_blocks = HashSet::new();
    collect_statement_blocks(&cst.root, &tokens.tokens, &mut statement_blocks);
    collect_rec_groups(&tokens.tokens, &mut statement_blocks);
    let mut blocks = HashSet::new();
    collect_blocks(&cst.root, &tokens.tokens, &mut blocks, &mut delimiters);
    collect_rec_groups(&tokens.tokens, &mut blocks);
    blocks.extend((0..tokens.tokens.len()).filter(|open| {
        tokens.tokens[*open].kind == TokenKind::PunctuationBraceLeft
            && member_body_for_open(*open, &tokens.tokens, &angles).is_some()
    }));
    blocks.retain(|open| delimiters.contains_line_break(*open, &tokens.tokens));
    collect_broken_matches(&cst.root, &tokens.tokens, &delimiters, &mut blocks);
    // A break before the closing brace alone leaves the first arm inline.
    for &open in match_body_braces.difference(&blocks) {
        if let Some(close) = delimiters.matching(open) {
            if follows_line_break(&tokens.tokens, close) {
                delimiters.block_line_starts.insert(close);
            }
        }
    }
    let mut pending = HashSet::new();
    for &open in &delimiters.results {
        let Some(close) = delimiters.matching(open) else {
            continue;
        };
        if token_lines[open] == token_lines[close] {
            continue;
        }
        let first = (open + 1..close).find(|&i| is_content(&tokens.tokens, i));
        if first.is_some_and(|i| follows_line_break(&tokens.tokens, i))
            || follows_line_break(&tokens.tokens, close)
            || delimiters.contains_comment(open)
        {
            blocks.insert(open);
        } else {
            pending.insert(open);
        }
    }
    delimiters.start_lines_at_braces(&blocks, &tokens.tokens);
    // Keep both braces together only if joining continuations removes every
    // break inside the result. Width-based splitting still happens below.
    if !pending.is_empty() {
        for line in read_lines(&delimiters) {
            if let LogicalLine::Content(indices) = line {
                for &index in &indices {
                    if pending.contains(&index)
                        && delimiters
                            .matching(index)
                            .is_some_and(|close| close <= *indices.last().unwrap())
                    {
                        pending.remove(&index);
                    }
                }
            }
        }
        delimiters.start_lines_at_braces(&pending, &tokens.tokens);
    }
    // Breaking a line inside a block opens the groups around the block, which
    // changes the lines before it too. Lay out again after opening them, so
    // that the result is the one a later run finds.
    loop {
        let lines = read_lines(&delimiters);
        let groups = delimiters.groups_around_blocks(&lines, &tokens.tokens, &angles);
        if !groups.is_empty() {
            if !delimiters.break_enclosing_blocks(&groups, &tokens.tokens) {
                delimiters.open_groups(groups, &tokens.tokens);
            }
            continue;
        }
        let split = |line, line_width, delimiters: &Delimiters| {
            split_long_line(
                line,
                &tokens.tokens,
                &angles,
                delimiters,
                &statement_blocks,
                &member_bodies,
                &continuations,
                line_width,
            )
        };
        let mut lines: VecDeque<LogicalLine> = lines
            .into_iter()
            .flat_map(|line| split(line, line_width, &delimiters))
            .collect();
        let mut groups =
            delimiters.groups_around_blocks(lines.make_contiguous(), &tokens.tokens, &angles);
        let mut output = Vec::new();
        let mut depths: Vec<usize> = Vec::new();
        let mut implementation_member_seen = false;
        let mut leading_comments = None;
        // Delimiters left open by earlier logical lines, innermost last, with the
        // indent of the physical line where each construct starts.
        let mut open_constructs: Vec<OpenConstruct> = Vec::new();
        let mut places = HashMap::new();

        while let Some(line) = lines.pop_front() {
            let LogicalLine::Content(content) = line else {
                leading_comments = None;
                push_blank_line(&mut output);
                continue;
            };
            let (indices, comment) = split_trailing_comment(&content, &tokens.tokens);
            let Some(first) = indices.first().copied() else {
                continue;
            };
            if declaration_starts.contains(&first) {
                depths.clear();
                open_constructs.clear();
                implementation_member_seen = false;
            }
            let leading_closers = leading_closers(indices, &tokens.tokens, &angles);
            let structural_depth = depths[..depths.len().saturating_sub(leading_closers)]
                .iter()
                .sum::<usize>();
            let continuation = usize::from(declaration_continuations[first]);
            let do_item_continuation =
                do_item_continuation(do_items[first], &token_lines, first, &tokens.tokens);
            let branch_continuation = delimiters.branch_depth(first);
            open_constructs.retain(|construct| construct.close >= first);
            let constructs = open_constructs.clone();
            let indent = structural_depth
                + continuation
                + do_item_continuation
                + if leading_closers > 1 {
                    0
                } else {
                    branch_continuation
                };
            let shift = shift_inside(&mut open_constructs, indent, leading_closers);
            let continuation = continuations.line(first, &tokens.tokens, &delimiters, &places);
            let mut indent = indent + shift;
            let mut else_indents = Vec::new();
            if let Some(continuation) = continuation {
                indent = indent.max(continuation.indent);
                else_indents = continuation.else_indents;
                // The added indent leaves less room than the line had when it was
                // split, so it may have to split after all.
                let room = line_width.saturating_sub(indent * 2);
                let parts = split(LogicalLine::Content(content.clone()), room, &delimiters);
                if parts.len() > 1 {
                    groups.extend(delimiters.groups_around_blocks(&parts, &tokens.tokens, &angles));
                    open_constructs = constructs;
                    for part in parts.into_iter().rev() {
                        lines.push_front(part);
                    }
                    continue;
                }
            }
            let mut line_places = HashMap::new();
            let mut splits = Splits::default();
            let formatted = format_logical_line(
                indices,
                &tokens.tokens,
                &angles,
                &delimiters,
                &member_bodies,
                indent,
                line_width,
                &else_indents,
                &mut line_places,
                &mut splits,
            );
            // A line broken inside a block would end a statement there, so break
            // at the block's braces instead. Lay out each part as its own line,
            // as a later run reads them.
            let position = |token: usize| indices.iter().position(|index| *index == token);
            let enclosing_block_cuts = |mut token: usize, cuts: &mut Vec<usize>| {
                while let Some(open) = delimiters.enclosing(token) {
                    if is_block_brace(open, &tokens.tokens, &delimiters) {
                        if let Some(open_pos) = position(open) {
                            let close_pos = delimiters
                                .matching(open)
                                .and_then(position)
                                .unwrap_or(indices.len());
                            cuts.push(open_pos + 1);
                            cuts.push(close_pos);
                        }
                    }
                    token = open;
                }
            };
            let items = block_items(indices, &tokens.tokens, &delimiters);
            let mut cuts = if formatted.len() > 1 && items.len() > 1 {
                // The items come apart before anything inside them, as in
                // `split_long_line`.
                items
                    .iter()
                    .scan(0, |end, item| {
                        *end += item.len();
                        Some(*end)
                    })
                    .collect()
            } else if let Some(open) = splits.blocks.iter().copied().min() {
                let open_pos = position(open).expect("broken block in its line");
                let close_pos = delimiters
                    .matching(indices[open_pos])
                    .and_then(position)
                    .unwrap_or(indices.len());
                let mut cuts = vec![open_pos + 1, close_pos];
                enclosing_block_cuts(open, &mut cuts);
                cuts
            } else if !splits.starts.is_empty() {
                // Items that no longer share a line put the braces of their
                // enclosing blocks on lines of their own too.
                let mut cuts = Vec::new();
                for start in &splits.starts {
                    cuts.push(position(*start).expect("split start in its line"));
                    enclosing_block_cuts(*start, &mut cuts);
                }
                cuts
            } else {
                Vec::new()
            };
            cuts.sort_unstable();
            cuts.dedup();
            if !cuts.is_empty() {
                open_constructs = constructs;
                let mut parts = Vec::new();
                let mut from = 0;
                for cut in cuts.into_iter().chain([indices.len()]) {
                    if cut > from {
                        parts.push(indices[from..cut].to_vec());
                    }
                    from = cut;
                }
                if let (Some(comment), Some(last)) = (comment, parts.last_mut()) {
                    last.push(comment);
                }
                let parts: Vec<_> = parts
                    .into_iter()
                    .flat_map(|part| split(LogicalLine::Content(part), line_width, &delimiters))
                    .collect();
                groups.extend(delimiters.groups_around_blocks(&parts, &tokens.tokens, &angles));
                for line in parts.into_iter().rev() {
                    lines.push_front(line);
                }
                continue;
            }
            // Only committed lines count. A split above can put a member on a
            // new line, and a trailing comment belongs to the preceding code.
            if tokens.tokens[first].kind == TokenKind::TriviaComment {
                leading_comments.get_or_insert(output.len());
            } else {
                let start = leading_comments.take().unwrap_or(output.len());
                let implementation_member = member_bodies[first]
                    == Some(MemberBody::Implementation)
                    && starts_bodyless_member(
                        indices,
                        &tokens.tokens,
                        Some(MemberBody::Implementation),
                    );
                if ((declaration_starts.contains(&first)
                    && !starts_import(&tokens.tokens[first..]))
                    || (implementation_member && implementation_member_seen))
                    && start > 0
                    && !output[start - 1].is_empty()
                {
                    output.insert(start, String::new());
                }
                implementation_member_seen |= implementation_member;
            }
            // A group that breaks outside the block it is around has lines of
            // its own on both sides.
            groups.extend(
                line_places
                    .iter()
                    .filter(|(index, place)| {
                        place.starts_line && !is_close_delimiter(tokens.tokens[**index].kind)
                    })
                    .filter_map(|(index, _)| delimiters.enclosing(*index))
                    .filter(|open| *open < first && delimiters.hugs(*open, &tokens.tokens)),
            );
            output.extend(formatted);
            if let (Some(comment), Some(last)) = (comment, output.last_mut()) {
                last.push(' ');
                last.push_str(tokens.tokens[comment].raw.trim_end());
            }
            record_open_constructs(
                indices,
                &tokens.tokens,
                &angles,
                &delimiters,
                &match_keywords,
                &line_places,
                shift,
                &mut open_constructs,
            );
            places.extend(line_places);
            for (position, index) in indices.iter().copied().enumerate() {
                if tokens.tokens[index].kind == TokenKind::PunctuationBraceLeft
                    && member_body_for_open(index, &tokens.tokens, &angles)
                        == Some(MemberBody::Implementation)
                {
                    implementation_member_seen = starts_bodyless_member(
                        &indices[position + 1..],
                        &tokens.tokens,
                        Some(MemberBody::Implementation),
                    );
                } else if tokens.tokens[index].kind == TokenKind::PunctuationBraceRight
                    && member_bodies[index] == Some(MemberBody::Implementation)
                {
                    implementation_member_seen = false;
                }
            }
            update_depths(&mut depths, indices, &tokens.tokens, &angles, &delimiters);
        }

        if !groups.is_empty() {
            if !delimiters.break_enclosing_blocks(&groups, &tokens.tokens) {
                delimiters.open_groups(groups, &tokens.tokens);
            }
            continue;
        }

        while output.last().is_some_and(|line| line.is_empty()) {
            output.pop();
        }
        output.push(String::new());
        return output.join("\n");
    }
}

/// Splits a long logical line where a later run reads it as several lines:
/// before closers that share a line, at the braces of an inline statement
/// block, and after the `;` that separates a block's items. Long inline blocks
/// split at their existing structural boundaries before applications wrap, so
/// local bindings receive their own indent.
fn split_long_line(
    line: LogicalLine,
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    statement_blocks: &HashSet<usize>,
    member_bodies: &[Option<MemberBody>],
    continuations: &Continuations,
    line_width: usize,
) -> Vec<LogicalLine> {
    let LogicalLine::Content(content) = &line else {
        return vec![line];
    };
    let (indices, comment) = split_trailing_comment(content, tokens);
    // Closers that share a line each get their own line, except for those that
    // follow the block they are around. Lay them out the way a later run reads
    // them.
    let closers = leading_closers(indices, tokens, angles);
    let mut lines: Vec<_> = indices[..closers]
        .chunk_by(|_, close| {
            delimiters
                .matching(*close)
                .is_some_and(|open| delimiters.hugs(open, tokens))
        })
        .map(<[usize]>::to_vec)
        .collect();
    if lines.len() > 1 && closers == indices.len() {
        if let Some(last) = lines.last_mut() {
            last.extend(comment);
        }
        return lines.into_iter().map(LogicalLine::Content).collect();
    }
    if display_width(&render_flat(indices, tokens, angles)) <= line_width {
        return vec![line];
    }
    // The items of the block that the line is in come apart before anything
    // inside them. Each one may then fit on its own line.
    let items = block_items(indices, tokens, delimiters);
    if items.len() > 1 {
        let last = items.len() - 1;
        return items
            .into_iter()
            .enumerate()
            .flat_map(|(at, item)| {
                let mut item = item.to_vec();
                if at == last {
                    item.extend(comment);
                }
                split_long_line(
                    LogicalLine::Content(item),
                    tokens,
                    angles,
                    delimiters,
                    statement_blocks,
                    member_bodies,
                    continuations,
                    line_width,
                )
            })
            .collect();
    }
    let mut blocks: Vec<_> = indices
        .iter()
        .copied()
        .filter_map(|open| {
            let member_body = tokens[open].kind == TokenKind::PunctuationBraceLeft
                && member_body_for_open(open, tokens, angles).is_some();
            if !statement_blocks.contains(&open) && !member_body {
                return None;
            }
            let close = delimiters.matching(open)?;
            indices.contains(&close).then_some((open, close))
        })
        .collect();
    // An enclosing block around a split block must also put its braces on
    // lines of their own, so a second pass produces the same layout.
    let mut cursor = 0;
    while cursor < blocks.len() {
        let mut token = blocks[cursor].0;
        cursor += 1;
        while let Some(open) = delimiters.enclosing(token) {
            if is_block_brace(open, tokens, delimiters) {
                if let Some(close) = delimiters.matching(open) {
                    if indices.contains(&close) && !blocks.iter().any(|(o, _)| *o == open) {
                        blocks.push((open, close));
                    }
                }
            }
            token = open;
        }
    }
    // A block inside another one may fit on a line once that one is split.
    let nested: Vec<_> = blocks
        .iter()
        .filter(|(open, _)| {
            blocks
                .iter()
                .any(|(outer, close)| outer < open && open < close)
        })
        .copied()
        .collect();
    blocks.retain(|block| !nested.contains(block));
    // A later run reads a line broken after a `;` as its own logical line
    // unless the brace around it joins its lines (a record, a match body),
    // so split there now and lay out each part the same way.
    let separates_items = |open: usize| {
        blocks.iter().any(|(block, _)| *block == open)
            || tokens[open].kind == TokenKind::PunctuationBraceLeft
                && !delimiters.joinable_open(open)
                && !delimiters.match_body_open(open)
                && !nested.iter().any(|(block, _)| *block == open)
    };
    if blocks.is_empty()
        && !indices
            .iter()
            .any(|index| tokens[*index].kind == TokenKind::PunctuationSemicolon)
    {
        return vec![line];
    }
    let mut result = Vec::new();
    let mut part: Vec<usize> = Vec::new();
    // Delimiters open at the current token, innermost last. A `;` splits
    // only when it separates the items of a split block itself, not the
    // arms of an inline match nested inside one.
    let mut open_delimiters = Vec::new();
    for (position, index) in indices.iter().copied().enumerate() {
        let kind = tokens[index].kind;
        if !part.is_empty()
            && (blocks.iter().any(|(_, close)| *close == index)
                || is_close_delimiter(kind)
                    && part
                        .iter()
                        .all(|prev| is_close_delimiter(tokens[*prev].kind))
                    && delimiters
                        .matching(index)
                        .is_none_or(|open| !delimiters.hugs(open, tokens)))
        {
            result.push(LogicalLine::Content(std::mem::take(&mut part)));
        }
        part.push(index);
        if is_close_delimiter(kind) {
            open_delimiters.pop();
        }
        let next = &indices[position + 1..];
        let closes_block = |index: usize| blocks.iter().any(|(_, close)| *close == index);
        let splits_here = if kind == TokenKind::PunctuationSemicolon {
            // After a split block, the next item starts a line too.
            open_delimiters.last().map_or_else(
                || position > 0 && closes_block(indices[position - 1]),
                |open| separates_items(*open),
            )
        } else if closes_block(index) {
            // A `;` ends the item on the line of the closing brace. A later run
            // joins an `else` or an operator to that line, so keep them there
            // now. A value there is an argument, and would start an item of its
            // own on another line.
            next.first().is_none_or(|following| {
                tokens[*following].kind != TokenKind::PunctuationSemicolon
                    && !should_join(
                        &part,
                        next,
                        0,
                        1,
                        tokens,
                        delimiters,
                        angles,
                        member_bodies,
                        continuations,
                    )
            })
        } else {
            blocks.iter().any(|(open, _)| *open == index)
        };
        if splits_here {
            result.push(LogicalLine::Content(std::mem::take(&mut part)));
        }
        if is_open_delimiter(kind) {
            open_delimiters.push(index);
        }
    }
    if !part.is_empty() {
        result.push(LogicalLine::Content(part));
    }
    if let (Some(comment), Some(LogicalLine::Content(last))) = (comment, result.last_mut()) {
        last.push(comment);
    }
    if nested.is_empty() || result.len() < 2 {
        return result;
    }
    result
        .into_iter()
        .flat_map(|part| {
            split_long_line(
                part,
                tokens,
                angles,
                delimiters,
                statement_blocks,
                member_bodies,
                continuations,
                line_width,
            )
        })
        .collect()
}

/// The parts of a line after each `;` that ends an item of the block around
/// the line. A `;` between the arms of a match or the fields of a record stays.
fn block_items<'a>(
    indices: &'a [usize],
    tokens: &[Token],
    delimiters: &Delimiters,
) -> Vec<&'a [usize]> {
    indices
        .split_inclusive(|index| {
            tokens[*index].kind == TokenKind::PunctuationSemicolon
                && delimiters.enclosing(*index).is_none_or(|open| {
                    open < indices[0]
                        && tokens[open].kind == TokenKind::PunctuationBraceLeft
                        && !delimiters.joinable_open(open)
                        && !delimiters.match_body_open(open)
                })
        })
        .collect()
}

fn collect_statement_blocks(node: &CstNode, tokens: &[Token], blocks: &mut HashSet<usize>) {
    blocks.extend(statement_block_open(node, tokens));
    for child in &node.children {
        collect_statement_blocks(child, tokens, blocks);
    }
}

/// The opening brace of a block or `do` expression with items. A record, and an
/// operator whose left side is a block, start with a brace too.
fn statement_block_open(node: &CstNode, tokens: &[Token]) -> Option<usize> {
    let has = |kind: &str| node.children.iter().any(|child| child.kind == kind);
    if node.kind != "complete-expression" || !has("complete-block-item") && !has("complete-do-item")
    {
        return None;
    }
    let mut content = (node.start_token..node.end_token).filter(|index| is_content(tokens, *index));
    let first = content.next()?;
    let open = match tokens[first].kind {
        TokenKind::KeywordDo => content.next()?,
        _ => first,
    };
    (tokens[open].kind == TokenKind::PunctuationBraceLeft).then_some(open)
}

/// The opening brace of a block or `do` expression that holds only its result.
/// The result starts after the brace, unlike the left side of an operator.
fn result_block_open(node: &CstNode, tokens: &[Token]) -> Option<usize> {
    let [result] = node.children.as_slice() else {
        return None;
    };
    if node.kind != "complete-expression" || result.kind != "complete-expression" {
        return None;
    }
    let mut content =
        (node.start_token..result.start_token).filter(|index| !is_trivia(tokens[*index].kind));
    let first = content.next()?;
    let open = match tokens[first].kind {
        TokenKind::KeywordDo => content.next()?,
        _ => first,
    };
    (tokens[open].kind == TokenKind::PunctuationBraceLeft).then_some(open)
}

/// The opening brace of a `for` body, which follows the source of the values.
fn for_body_open(node: &CstNode, tokens: &[Token]) -> Option<usize> {
    let mut content =
        (node.start_token..node.end_token).filter(|index| !is_trivia(tokens[*index].kind));
    let is_for =
        node.kind == "complete-expression" && tokens[content.next()?].kind == TokenKind::KeywordFor;
    let [source, _] = node.children.as_slice() else {
        return None;
    };
    (source.end_token..node.end_token)
        .find(|index| is_for && tokens[*index].kind == TokenKind::PunctuationBraceLeft)
}

fn collect_blocks(
    node: &CstNode,
    tokens: &[Token],
    blocks: &mut HashSet<usize>,
    delimiters: &mut Delimiters,
) {
    blocks.extend(statement_block_open(node, tokens));
    delimiters.results.extend(result_block_open(node, tokens));
    if let Some(open) = for_body_open(node, tokens) {
        // The pattern holds no `<-`, so the first one belongs to this `for`.
        delimiters.for_binds.extend(
            (node.start_token..open).find(|index| tokens[*index].kind == TokenKind::OperatorBind),
        );
        // A body with statements spans both braces. A lone result sits
        // strictly inside them, even when the result is itself a block.
        let body = &node.children[1];
        if open < body.start_token
            && delimiters
                .matching(open)
                .is_some_and(|close| body.end_token <= close)
        {
            delimiters.results.insert(open);
        } else {
            blocks.insert(open);
        }
    }
    for child in &node.children {
        collect_blocks(child, tokens, blocks, delimiters);
    }
}

/// Collects the match bodies on several lines. A line break after a `;` only
/// folds a body on one line, and one before the `}` can come from a block in
/// the last arm, so they do not count.
fn collect_broken_matches(
    node: &CstNode,
    tokens: &[Token],
    delimiters: &Delimiters,
    bodies: &mut HashSet<usize>,
) {
    let arms = node
        .children
        .iter()
        .filter(|child| child.kind == "complete-arm");
    let mut starts = arms
        .filter_map(|arm| (arm.start_token..arm.end_token).find(|i| is_content(tokens, *i)))
        .peekable();
    if let Some(open) = starts.peek().and_then(|first| delimiters.enclosing(*first)) {
        let breaks_before = |index: usize| {
            let previous = tokens[..index].iter().rev().find(|token| {
                !matches!(
                    token.kind,
                    TokenKind::TriviaSpace | TokenKind::TriviaNewline
                )
            });
            previous.is_some_and(|token| token.kind != TokenKind::PunctuationSemicolon)
                && follows_line_break(tokens, index)
        };
        if starts.any(breaks_before) {
            bodies.insert(open);
        }
    }
    for child in &node.children {
        collect_broken_matches(child, tokens, delimiters, bodies);
    }
}

fn collect_rec_groups(tokens: &[Token], blocks: &mut HashSet<usize>) {
    blocks.extend((0..tokens.len()).filter_map(|rec| {
        let open = (rec + 1..tokens.len()).find(|index| !is_trivia(tokens[*index].kind))?;
        (tokens[rec].raw == "rec" && tokens[open].kind == TokenKind::PunctuationBraceLeft)
            .then_some(open)
    }));
}

fn is_content(tokens: &[Token], index: usize) -> bool {
    !matches!(
        tokens[index].kind,
        TokenKind::TriviaSpace | TokenKind::TriviaNewline
    )
}

fn follows_line_break(tokens: &[Token], index: usize) -> bool {
    tokens[..index]
        .iter()
        .rev()
        .take_while(|token| {
            matches!(
                token.kind,
                TokenKind::TriviaSpace | TokenKind::TriviaNewline
            )
        })
        .any(|token| token.kind == TokenKind::TriviaNewline)
}

/// Maps each match body's opening brace to its `match` keyword.
fn collect_match_body_braces(node: &CstNode, tokens: &[Token], braces: &mut HashMap<usize, usize>) {
    if let Some(keyword) = (node.start_token..node.end_token)
        .find(|index| !is_trivia(tokens[*index].kind))
        .filter(|index| {
            node.kind == "complete-expression" && tokens[*index].kind == TokenKind::KeywordMatch
        })
    {
        if let Some(first_arm) = node
            .children
            .iter()
            .find(|child| child.kind == "complete-arm")
        {
            if let Some(open) = (node.start_token..first_arm.start_token)
                .rev()
                .find(|index| tokens[*index].kind == TokenKind::PunctuationBraceLeft)
            {
                braces.insert(open, keyword);
            }
        }
    }
    for child in &node.children {
        collect_match_body_braces(child, tokens, braces);
    }
}

#[derive(Clone, Debug)]
enum LogicalLine {
    Blank,
    Content(Vec<usize>),
}

/// Separates the `//` comment that ends a logical line from its code.
///
/// The code is laid out as if the comment were absent, and the comment then
/// follows the last token. A line holding only a comment has no code to
/// separate it from and stays whole.
fn split_trailing_comment<'a>(
    indices: &'a [usize],
    tokens: &[Token],
) -> (&'a [usize], Option<usize>) {
    match indices.split_last() {
        Some((last, code))
            if !code.is_empty() && tokens[*last].kind == TokenKind::TriviaComment =>
        {
            (code, Some(*last))
        }
        _ => (indices, None),
    }
}

fn logical_lines(
    source_lines: &[SourceLine],
    tokens: &[Token],
    delimiters: &Delimiters,
    angles: &HashSet<usize>,
    member_bodies: &[Option<MemberBody>],
    declaration_starts: &HashSet<usize>,
    continuations: &Continuations,
) -> Vec<LogicalLine> {
    let mut result = Vec::new();
    let mut pending: Option<(Vec<usize>, usize)> = None;

    // An `else` that a comment keeps apart from its `then` starts a line even
    // where the source wrote it after the end of the `then` branch.
    let lines = source_lines.iter().flat_map(|line| {
        let indices = significant_indices(tokens, line.start, line.end);
        let parts: Vec<_> = indices
            .chunk_by(|_, next| {
                !continuations.starts_else_line(*next) && !delimiters.starts_group_line(*next)
            })
            .map(<[usize]>::to_vec)
            .collect();
        let parts = if parts.is_empty() {
            vec![Vec::new()]
        } else {
            parts
        };
        parts.into_iter().map(|indices| (indices, line.indent))
    });
    for (indices, indent) in lines {
        if indices.is_empty() {
            if let Some((content, _)) = pending.take() {
                result.push(LogicalLine::Content(content));
            }
            if !matches!(result.last(), Some(LogicalLine::Blank)) {
                result.push(LogicalLine::Blank);
            }
            continue;
        }

        if let Some((current, current_indent)) = pending.as_mut() {
            // A bodyless member inside a completed block is not a header
            // continuation across the next shared CST declaration boundary.
            if !declaration_starts.contains(&indices[0])
                && should_join(
                    current,
                    &indices,
                    *current_indent,
                    indent,
                    tokens,
                    delimiters,
                    angles,
                    member_bodies,
                    continuations,
                )
            {
                current.extend(indices);
                continue;
            }
            let (complete, _) = pending
                .replace((indices, indent))
                .expect("pending logical line");
            result.push(LogicalLine::Content(complete));
        } else {
            pending = Some((indices, indent));
        }
    }

    if let Some((content, _)) = pending {
        result.push(LogicalLine::Content(content));
    }
    result
}

fn should_join(
    current: &[usize],
    next: &[usize],
    current_indent: usize,
    next_indent: usize,
    tokens: &[Token],
    delimiters: &Delimiters,
    angles: &HashSet<usize>,
    member_bodies: &[Option<MemberBody>],
    continuations: &Continuations,
) -> bool {
    // A comment runs to the end of its line, so nothing can follow it. A
    // comment at the end of the next line does not keep the two lines apart.
    let is_comment = |index: &usize| tokens[*index].kind == TokenKind::TriviaComment;
    if current.last().is_some_and(is_comment) || next.first().is_some_and(is_comment) {
        return false;
    }
    let previous = *current.last().expect("non-empty logical line");
    let following = next[0];
    let previous_token = &tokens[previous];
    let following_token = &tokens[following];
    let enclosing = delimiters.enclosing(following);

    if continuations.starts_else_line(following) || delimiters.starts_group_line(following) {
        return false;
    }

    // A comment inside a group keeps the group on several lines. Its items
    // then stay on the lines they were written on, so that a comment keeps
    // describing the same items.
    if enclosing.is_some_and(|open| {
        delimiters.contains_comment(open)
            && (previous == open
                || previous_token.kind == TokenKind::PunctuationComma
                    && !delimiters.separates_type_arguments(previous))
    }) {
        return false;
    }

    // Inside an item of an opened group a line break means nothing.
    if enclosing.is_some_and(|open| delimiters.opened_group(open)) {
        return true;
    }

    // Type arguments always continue, also inside a group that keeps its
    // lines, as in `{ x: Either<Int,` before `Bool> }`.
    let type_arguments_continue = delimiters.separates_type_arguments(previous)
        || delimiters.separates_type_arguments(following)
        || angles.contains(&previous) && previous_token.raw == "<"
        || angles.contains(&following) && matches!(following_token.raw.as_str(), "<" | ">");
    if type_arguments_continue {
        return true;
    }

    if matches!(
        previous_token.kind,
        TokenKind::KeywordMatch | TokenKind::KeywordDo | TokenKind::KeywordFor
    ) || delimiters.for_binds.contains(&following)
        || delimiters.match_body_open(following)
    {
        return true;
    }

    if let Some(open) = current.iter().rev().find(|index| {
        is_open_delimiter(tokens[**index].kind)
            && delimiters
                .matching(**index)
                .is_some_and(|close| close > previous)
    }) {
        return delimiters.joinable_open(*open)
            || delimiters.results.contains(open)
            // A match body on several lines starts its arms on their own, so
            // this one is on one line and a break inside an arm means nothing.
            || delimiters.match_body_open(*open)
                && (previous_token.kind == TokenKind::PunctuationSemicolon
                    || !delimiters.contains_comment(*open));
    }

    if continuations.starts_item(following) {
        return false;
    }

    // Inside a group `|` starts the generators of a comprehension, which
    // continue the element. Elsewhere it starts a variant of a type.
    if following_token.raw == "|" {
        return enclosing.is_some();
    }

    // The closer follows the block that ends the only item of its group. A
    // group with a comment keeps its lines, and an opened group has its own.
    if is_close_delimiter(following_token.kind) {
        return enclosing.is_some_and(|open| delimiters.hugs(open, tokens));
    }

    // Inside an item a line that starts with an argument always continues the
    // application. The indent of the source only decides between two items.
    if (next_indent > current_indent || continuations.continues_item(following))
        && ends_application_atom(previous_token.kind)
        && starts_application_atom(following_token)
    {
        return true;
    }

    // Only a semicolon in this group starts a new statement. A nested
    // block's separators belong to the expression containing that block.
    let statement = current
        .iter()
        .rposition(|index| {
            tokens[*index].kind == TokenKind::PunctuationSemicolon
                && delimiters.enclosing(*index) == enclosing
        })
        .map_or(current, |separator| &current[separator + 1..]);
    let declaration_header_continues = !statement
        .iter()
        .any(|index| tokens[*index].kind == TokenKind::OperatorEquals)
        && statement.iter().any(|index| {
            tokens[*index].kind == TokenKind::KeywordFn
                || tokens[*index].kind == TokenKind::KeywordLet
        });
    if !statement.is_empty() && starts_top_level_header(statement, tokens, delimiters, angles) {
        return true;
    }
    if declaration_header_continues {
        return !starts_bodyless_member(
            next,
            tokens,
            member_bodies.get(following).copied().flatten(),
        );
    }

    if previous_token.kind == TokenKind::PunctuationComma
        || (!angles.contains(&previous) && is_trailing_operator(previous_token))
        || (!angles.contains(&following) && is_leading_operator(following_token))
        || matches!(
            following_token.kind,
            TokenKind::OperatorArrow
                | TokenKind::KeywordWith
                | TokenKind::KeywordFails
                | TokenKind::KeywordThen
                | TokenKind::KeywordElse
        )
        || matches!(
            previous_token.kind,
            TokenKind::KeywordIf | TokenKind::KeywordThen | TokenKind::KeywordElse
        )
        || following_token.raw == "where"
    {
        return true;
    }

    if is_open_delimiter(previous_token.kind) && delimiters.joinable_open(previous) {
        return true;
    }
    if is_close_delimiter(following_token.kind)
        && delimiters
            .matching(following)
            .is_some_and(|open| delimiters.joinable_open(open))
    {
        return true;
    }
    false
}

/// Whether the line `indices` ends inside the header of a declaration of a
/// type, trait, instance, impl or custom operator, before its body.
fn starts_top_level_header(
    indices: &[usize],
    tokens: &[Token],
    delimiters: &Delimiters,
    angles: &HashSet<usize>,
) -> bool {
    if delimiters.enclosing(indices[0]).is_some() {
        return false;
    }
    let mut words = indices.iter().map(|index| tokens[*index].raw.as_str());
    let mut deprecated = false;
    loop {
        match words.next() {
            // What deprecates a declaration may stand on a line of its own.
            None => {
                return !deprecated
                    || indices.last().is_some_and(|last| {
                        matches!(tokens[*last].raw.as_str(), "deprecated" | "since")
                    });
            }
            Some("pub" | "opaque") => {}
            Some("deprecated") => deprecated = true,
            Some(word) if deprecated && (word == "since" || word.starts_with('"')) => {}
            // Standard operator overloads are impl members, excluded above.
            // A brace in an operator signature can open a record type.
            Some("operator") => {
                return !indices
                    .iter()
                    .any(|index| tokens[*index].kind == TokenKind::OperatorEquals);
            }
            Some("type" | "newtype" | "alias" | "struct" | "trait" | "instance" | "impl") => {
                break;
            }
            Some(_) => return false,
        }
    }
    let mut type_arguments = 0usize;
    for index in indices {
        match tokens[*index].raw.as_str() {
            "<" if angles.contains(index) => type_arguments += 1,
            ">" if angles.contains(index) => type_arguments = type_arguments.saturating_sub(1),
            "=" | "{" if type_arguments == 0 && delimiters.enclosing(*index).is_none() => {
                return false;
            }
            _ => {}
        }
    }
    true
}

/// Whether the line `indices` starts a member of a body. The words that tell
/// may be on later lines, as in `namespace // counters` before its name.
fn starts_bodyless_member(
    indices: &[usize],
    tokens: &[Token],
    member_body: Option<MemberBody>,
) -> bool {
    let Some(first) = indices.first().filter(|first| is_code(&tokens[**first])) else {
        return false;
    };
    let code: Vec<_> = tokens[*first..]
        .iter()
        .filter(|token| is_code(token))
        .take(3)
        .collect();
    let raw = |position: usize| code.get(position).map(|token| token.raw.as_str());
    let kind = |position: usize| code.get(position).map(|token| token.kind);

    let deprecated_clause =
        raw(0) == Some("deprecated") && kind(1) == Some(TokenKind::LiteralString);
    match member_body {
        Some(MemberBody::Trait) => raw(0) == Some("fn") || deprecated_clause,
        Some(MemberBody::Foreign) => {
            if deprecated_clause
                || raw(0) == Some("namespace") && kind(1) == Some(TokenKind::IdentifierLower)
                || raw(0) == Some("opaque") && raw(1) == Some("type")
            {
                return true;
            }
            if !matches!(raw(0), Some("pure" | "task")) {
                return false;
            }
            match raw(1) {
                Some("fn" | "value") => true,
                Some("constructor" | "method" | "property") => raw(2) == Some("fn"),
                _ => false,
            }
        }
        Some(MemberBody::Implementation) => {
            (deprecated_clause || matches!(raw(0), Some("fn" | "effect" | "operator" | "pub")))
                && !continues_member_head(*first, tokens)
        }
        None => false,
    }
}

/// Whether the words before `first` already started its member: `pub`, or a
/// deprecation clause, which has a line of its own.
fn continues_member_head(first: usize, tokens: &[Token]) -> bool {
    let before: Vec<_> = tokens[..first]
        .iter()
        .rev()
        .filter(|token| is_code(token))
        .take(4)
        .collect();
    let raw = |position: usize| before.get(position).map(|token| token.raw.as_str());
    let clause = |position: usize, word: &str| {
        before
            .get(position)
            .is_some_and(|token| token.kind == TokenKind::LiteralString)
            && raw(position + 1) == Some(word)
    };
    raw(0) == Some("pub")
        || clause(0, "deprecated")
        || clause(0, "since") && clause(2, "deprecated")
}

/// The first token of each member of a foreign body, with the body's closing
/// brace. The syntax tree has no nodes for these members.
fn foreign_member_starts(
    source_lines: &[SourceLine],
    tokens: &[Token],
    delimiters: &Delimiters,
    member_bodies: &[Option<MemberBody>],
) -> Vec<(usize, usize)> {
    source_lines
        .iter()
        .filter_map(|line| {
            let indices = significant_indices(tokens, line.start, line.end);
            let first = *indices.first()?;
            let body = member_bodies[first].filter(|body| *body == MemberBody::Foreign);
            let close = delimiters.matching(delimiters.enclosing(first)?)?;
            (body.is_some() && starts_bodyless_member(&indices, tokens, body))
                .then_some((first, close))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MemberBody {
    Trait,
    Foreign,
    Implementation,
}

fn member_body_map(tokens: &[Token], angles: &HashSet<usize>) -> Vec<Option<MemberBody>> {
    let mut result = vec![None; tokens.len()];
    let mut bodies = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        result[index] = bodies.last().copied().flatten();
        match token.kind {
            TokenKind::PunctuationBraceLeft => {
                bodies.push(member_body_for_open(index, tokens, angles))
            }
            TokenKind::PunctuationBraceRight => {
                bodies.pop();
            }
            _ => {}
        }
    }
    result
}

fn member_body_for_open(
    open: usize,
    tokens: &[Token],
    angles: &HashSet<usize>,
) -> Option<MemberBody> {
    // Type-argument `>` not yet matched by a `<`, and `}` not yet matched by a
    // `{`, between the brace and the token being read. A record type in the
    // header's type arguments, as in `instance Tag<Box<{}>> {`, is not the body.
    let mut open_angles = 0usize;
    let mut braces = 0usize;
    for (index, token) in tokens[..open]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, token)| !is_trivia(token.kind))
    {
        let angle = angles.contains(&index);
        match (token.kind, token.raw.as_str()) {
            (_, ">") if angle => open_angles += 1,
            (_, "<") if angle => open_angles = open_angles.checked_sub(1)?,
            (TokenKind::PunctuationBraceRight, _) if open_angles > 0 => braces += 1,
            (TokenKind::PunctuationBraceLeft, _) if braces > 0 => braces -= 1,
            _ => {}
        }
        if braces > 0 || token.kind == TokenKind::PunctuationBraceLeft && open_angles > 0 {
            continue;
        }
        if matches!(
            token.kind,
            TokenKind::PunctuationBraceLeft | TokenKind::PunctuationBraceRight
        ) {
            break;
        }
        match token.raw.as_str() {
            "trait" => return Some(MemberBody::Trait),
            "foreign" | "namespace" => return Some(MemberBody::Foreign),
            "impl" | "instance" => return Some(MemberBody::Implementation),
            _ => {}
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn format_logical_line(
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    member_bodies: &[Option<MemberBody>],
    base_indent: usize,
    line_width: usize,
    else_indents: &[usize],
    places: &mut HashMap<usize, Place>,
    splits: &mut Splits,
) -> Vec<String> {
    let flat = render_flat(indices, tokens, angles);
    let needs_breaking = display_width(&flat) + base_indent * 2 > line_width;
    if needs_breaking {
        if let Some(operator) = structural_rhs_break(indices, tokens, angles) {
            let mut lines = format_logical_line(
                &indices[..=operator],
                tokens,
                angles,
                delimiters,
                member_bodies,
                base_indent,
                line_width,
                else_indents,
                places,
                splits,
            );
            lines.extend(format_logical_line(
                &indices[operator + 1..],
                tokens,
                angles,
                delimiters,
                member_bodies,
                base_indent + 1,
                line_width,
                else_indents,
                places,
                splits,
            ));
            return lines;
        }
    }

    let local = LocalDelimiters::new(indices, tokens, angles);
    let mut expanded = HashSet::new();
    if needs_breaking {
        mark_expanded_groups(
            indices,
            tokens,
            angles,
            delimiters,
            &local,
            base_indent,
            line_width,
            &mut expanded,
        );
    }

    let has_member_boundary = indices.iter().copied().any(|index| {
        tokens[index].kind == TokenKind::PunctuationBraceLeft
            && member_body_for_open(index, tokens, angles).is_some()
            || tokens[index].kind == TokenKind::PunctuationBraceRight
                && member_bodies.get(index).copied().flatten().is_some()
    });
    if expanded.is_empty() && !needs_breaking && !has_member_boundary {
        places.extend(indices.iter().enumerate().map(|(position, index)| {
            let place = Place {
                indent: base_indent,
                starts_line: position == 0,
            };
            (*index, place)
        }));
        return vec![format!("{}{}", "  ".repeat(base_indent), flat)];
    }

    let equals = top_level_equals(indices, tokens, angles);
    let signature_end = equals.or_else(|| {
        (!indices.is_empty() && is_callable_header(indices, tokens)).then_some(indices.len() - 1)
    });
    let signature_needs_breaking = signature_end.is_some_and(|end| {
        is_callable_header(&indices[..=end], tokens)
            && display_width(&render_flat(&indices[..=end], tokens, angles)) + base_indent * 2
                > line_width
    });
    let mut writer = LineWriter::new(base_indent, tokens, angles, places, splits);
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut in_signature = signature_end.is_some();
    let mut application_indent = None;
    // An application may break inside a group, also where the line holds just
    // one item of it.
    let inside_opened_group = indices
        .get(leading_closers(indices, tokens, angles))
        .and_then(|first| delimiters.enclosing(*first))
        .is_some_and(|open| delimiters.opened_group(open));
    let mut conditional_indents = else_indents.to_vec();
    let mut else_indent = base_indent;
    // Whether the operator chain of the current top-level segment fits on its
    // line. Decided once at the segment's first breakable operator, so a chain
    // either stays on one line or breaks before every operator.
    let mut segment_fits: Option<bool> = None;
    let mut segment_start = 0;
    let mut pipeline_breaks = HashSet::new();

    for (position, index) in indices.iter().copied().enumerate() {
        let token = &tokens[index];
        let next = indices.get(position + 1).copied();
        if stack.is_empty() && starts_operator_segment(position, token, equals, in_signature) {
            segment_fits = None;
            segment_start = position + 1;
        }
        let is_expanded_close = is_close_delimiter(token.kind)
            && local
                .matching_position(position)
                .is_some_and(|open| expanded.contains(&open));
        let is_member_body_close = token.kind == TokenKind::PunctuationBraceRight
            && member_bodies.get(index).copied().flatten().is_some();
        // A newline directly inside a match body ends the arm, so an inline
        // match only breaks after its `;` separators, never inside an arm.
        let directly_inside_match_body = stack.last().is_some_and(|(open, _)| {
            !expanded.contains(open) && delimiters.match_body_open(indices[*open])
        });
        if token.kind == TokenKind::KeywordElse && needs_breaking {
            let indent = conditional_indents.pop().unwrap_or(base_indent);
            if !directly_inside_match_body {
                else_indent = indent;
                writer.break_line(else_indent);
            }
        } else if is_member_body_close {
            if position > 0 {
                // A later run reads the closer as a line of its own.
                writer.splits.starts.push(index);
            }
            writer.break_line(if position == 0 {
                base_indent
            } else {
                base_indent.saturating_sub(1)
            });
        } else if is_expanded_close {
            let open_indent = stack
                .last()
                .map(|(_, child_indent)| child_indent.saturating_sub(1))
                .unwrap_or(base_indent);
            writer.break_line(open_indent);
        } else if position > 0
            && tokens[indices[position - 1]].kind == TokenKind::PunctuationColon
            && is_structural_expression_start(token.kind)
            && !(token.kind == TokenKind::PunctuationBraceLeft
                && brace_has_direct_field(index, tokens))
            && stack
                .last()
                .is_some_and(|(open, _)| expanded.contains(open))
        {
            let indent = stack
                .last()
                .map(|(_, child_indent)| child_indent + 1)
                .unwrap_or(base_indent + 1);
            writer.break_line(indent);
        } else if pipeline_breaks.contains(&position) {
            if let Some((_, child_indent)) = stack.last() {
                writer.break_line(child_indent + 1);
            }
        } else if needs_breaking && stack.is_empty() {
            let rhs_head_does_not_fit = position > 0
                && equals == Some(position - 1)
                && (display_width(&render_flat(&indices[..position], tokens, angles))
                    + base_indent * 2
                    + 1
                    + application_atom_width(
                        position, index, indices, tokens, angles, &local, &expanded,
                    )
                    > line_width
                    || expanded
                        .iter()
                        .copied()
                        .filter(|open| *open >= position)
                        .min()
                        .is_some_and(|open| {
                            let start = rhs_segment_start(
                                position,
                                indices,
                                tokens,
                                angles,
                                signature_needs_breaking,
                            );
                            display_width(&render_flat(&indices[start..=open], tokens, angles))
                                + base_indent * 2
                                > line_width
                        })
                    || expanded.is_empty()
                        && rhs_segment_width(
                            position,
                            indices,
                            tokens,
                            angles,
                            signature_needs_breaking,
                        ) + base_indent * 2
                            > line_width);
            let break_indent = if signature_needs_breaking
                && in_signature
                && (matches!(token.kind, TokenKind::KeywordWith | TokenKind::KeywordFails)
                    || token.raw == "where")
            {
                Some(base_indent)
            } else if signature_needs_breaking
                && (token.kind == TokenKind::OperatorArrow
                    || starts_signature_item(position, indices, tokens, angles, delimiters))
                && in_signature
                && writer.projected_width_by(
                    signature_arrow_segment_width(
                        position,
                        signature_end.expect("callable signature end"),
                        indices,
                        tokens,
                        angles,
                        delimiters,
                        &expanded,
                    ),
                    index,
                ) > line_width
            {
                Some(base_indent + 1)
            } else if token.kind == TokenKind::KeywordElse {
                Some(base_indent)
            } else if rhs_head_does_not_fit
                && !matches!(token.kind, TokenKind::PunctuationBraceLeft)
            {
                Some(base_indent + 1)
            } else if position > 0
                && !in_signature
                && !angles.contains(&index)
                && (is_breakable_operator(token)
                    || starts_composite_operator(position, indices, tokens))
                && !writer
                    .previous
                    .is_some_and(|previous| continues_operator_spelling(previous, index, tokens))
                && token.kind != TokenKind::OperatorApply
                && !is_prefix_operator(token, index, tokens, angles)
                && !writer
                    .previous
                    .is_some_and(|previous| tokens[previous].kind == TokenKind::KeywordIf)
                && !*segment_fits.get_or_insert_with(|| {
                    operator_segment_fits(
                        segment_start,
                        position,
                        indices,
                        tokens,
                        angles,
                        &expanded,
                        writer.current_width(),
                        line_width,
                    )
                })
            {
                Some(base_indent + 1)
            } else {
                None
            };
            if let Some(indent) = break_indent {
                writer.break_line(indent);
            }
        }

        let application_width =
            application_atom_width(position, index, indices, tokens, angles, &local, &expanded);
        let inside_parenthesized_atom = stack.iter().any(|(open, _)| {
            tokens[indices[*open]].kind == TokenKind::PunctuationParenLeft
                && !expanded.contains(open)
        });
        if needs_breaking
            && (!stack.is_empty() || inside_opened_group)
            && !inside_parenthesized_atom
            && !directly_inside_match_body
            && writer.projected_width_by(application_width, index) > line_width
            && writer.previous.is_some_and(|previous| {
                is_application_boundary(previous, index, next, tokens, angles)
            })
        {
            let candidate = stack
                .last()
                .map(|(_, child_indent)| child_indent + 1)
                .unwrap_or(writer.current_indent + 1);
            let indent = *application_indent.get_or_insert(candidate);
            writer.break_line(indent);
        }

        if token.kind == TokenKind::KeywordIf {
            conditional_indents.push(writer.current_indent);
        }
        // A variant that starts a line outside every delimiter starts a
        // logical line of its own in a later run.
        if position > 0
            && writer.previous.is_none()
            && token.raw == "|"
            && delimiters.enclosing(index).is_none()
        {
            writer.splits.starts.push(index);
        }
        writer.push(index);
        if Some(position) == equals {
            in_signature = false;
        }

        if token.kind == TokenKind::OperatorApply && needs_breaking && stack.is_empty() {
            writer.break_line(base_indent + 1);
        } else if matches!(token.kind, TokenKind::KeywordThen | TokenKind::KeywordElse)
            && needs_breaking
            && !directly_inside_match_body
            && !(token.kind == TokenKind::KeywordElse
                && indices
                    .get(position + 1)
                    .is_some_and(|next| tokens[*next].kind == TokenKind::KeywordIf))
        {
            let head_indent = if token.kind == TokenKind::KeywordThen {
                conditional_indents.last().copied().unwrap_or(base_indent)
            } else {
                else_indent
            };
            writer.break_line(head_indent + 1);
        }

        if is_open_delimiter(token.kind) && !angles.contains(&index) {
            let child_indent = writer.current_indent + 1;
            if expanded.contains(&position)
                && (matches!(
                    token.kind,
                    TokenKind::PunctuationParenLeft
                        | TokenKind::PunctuationSquareLeft
                        | TokenKind::PunctuationListLeft
                ) || token.kind == TokenKind::PunctuationBraceLeft
                    && delimiters.joinable_open(index))
            {
                mark_pipeline_breaks(
                    position,
                    indices,
                    tokens,
                    angles,
                    delimiters,
                    &local,
                    line_width.saturating_sub(child_indent * 2),
                    &mut pipeline_breaks,
                );
            }
            stack.push((position, child_indent));
            writer
                .open_delimiters
                .push((index, is_block_brace(index, tokens, delimiters)));
            if expanded.contains(&position)
                || token.kind == TokenKind::PunctuationBraceLeft
                    && member_body_for_open(index, tokens, angles).is_some()
            {
                writer.break_line(child_indent);
            }
        } else if is_close_delimiter(token.kind) && !angles.contains(&index) {
            stack.pop();
            writer.open_delimiters.pop();
        } else if token.kind == TokenKind::PunctuationComma
            && !delimiters.separates_type_arguments(index)
        {
            if let Some((open, child_indent)) = stack.last() {
                if expanded.contains(open) {
                    writer.break_line(*child_indent);
                }
            }
        } else if token.kind == TokenKind::PunctuationSemicolon {
            // A later run reads what follows the separator of a block's items
            // as a logical line of its own. So it does with the next arm of a
            // match whose body opens on an earlier line.
            if let Some(next) = next.filter(|_| {
                delimiters.enclosing(index).is_none_or(|open| {
                    is_block_brace(open, tokens, delimiters)
                        || delimiters.match_body_open(open) && !indices.contains(&open)
                })
            }) {
                writer.splits.starts.push(next);
            }
            // Match the indent a later run gives the next line as its own
            // logical line: one level per delimiter still open, and at least
            // one past the line where the innermost one starts.
            writer.break_line(
                stack
                    .last()
                    .map(|(_, child_indent)| (*child_indent).max(base_indent + stack.len()))
                    .unwrap_or(base_indent),
            );
        }
    }
    writer.finish()
}

/// Where the lines written for one logical line would be read by a later run
/// as separate logical lines, so laying them out together would not last.
#[derive(Default)]
struct Splits {
    /// Block braces a line break fell inside.
    blocks: Vec<usize>,
    /// Tokens that start a written line and a logical line of their own.
    starts: Vec<usize>,
}

/// A brace whose lines a later run reads as separate logical lines: a block,
/// or a member body. A newline directly inside a block ends a statement, so
/// only a line break at the brace itself keeps the block's meaning.
fn is_block_brace(index: usize, tokens: &[Token], delimiters: &Delimiters) -> bool {
    tokens[index].kind == TokenKind::PunctuationBraceLeft
        && !delimiters.joinable_open(index)
        && !delimiters.match_body_open(index)
}

/// A delimiter that stays open past the end of its logical line.
#[derive(Clone)]
struct OpenConstruct {
    close: usize,
    /// The indent of the physical line holding the construct's head: the
    /// `match` keyword of a match body, otherwise the opening delimiter.
    head_indent: usize,
    /// The indent added to the logical line that opened the construct.
    opener_shift: usize,
    /// The indent added to every line inside the construct.
    shift: Option<usize>,
    /// The most a construct left open together with an inner one may shift:
    /// the shift that inner construct took.
    shift_limit: Option<usize>,
}

/// The indent added to a logical line inside the open constructs.
///
/// Lines inside a construct keep the shift of the line that opened it, and
/// move further so they sit at least one level past the construct's head and
/// its closer at least at the head's level. This keeps a match whose header
/// wrapped onto a continuation line from printing its arms at the level of
/// `match` itself. A construct left open together with an inner one shifts no
/// more than that inner construct did, so the inner construct's wrapping does
/// not carry over to the lines after it closes.
fn shift_inside(
    open_constructs: &mut [OpenConstruct],
    indent: usize,
    leading_closers: usize,
) -> usize {
    let Some(innermost) = open_constructs.last() else {
        return 0;
    };
    let shift = innermost.shift.unwrap_or_else(|| {
        let minimum = if leading_closers == 0 {
            innermost.head_indent + 1
        } else {
            innermost.head_indent
        };
        let needed = minimum.saturating_sub(indent);
        let needed = innermost
            .shift_limit
            .map_or(needed, |limit| needed.min(limit));
        innermost.opener_shift.max(needed)
    });
    if let Some((innermost, enclosing)) = open_constructs.split_last_mut() {
        innermost.shift = Some(shift);
        for construct in enclosing
            .iter_mut()
            .filter(|construct| construct.shift.is_none())
        {
            construct.shift_limit.get_or_insert(shift);
        }
    }
    shift
}

#[allow(clippy::too_many_arguments)]
fn record_open_constructs(
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    match_keywords: &HashMap<usize, usize>,
    places: &HashMap<usize, Place>,
    shift: usize,
    open_constructs: &mut Vec<OpenConstruct>,
) {
    let Some(last) = indices.last().copied() else {
        return;
    };
    open_constructs.retain(|construct| construct.close > last);
    for index in indices.iter().copied() {
        if !is_open_delimiter(tokens[index].kind) || angles.contains(&index) {
            continue;
        }
        let Some(close) = delimiters.matching(index).filter(|close| *close > last) else {
            continue;
        };
        let head = match_keywords
            .get(&index)
            .copied()
            .filter(|keyword| places.contains_key(keyword))
            .unwrap_or(index);
        if let Some(head_indent) = places.get(&head).map(|place| place.indent) {
            open_constructs.push(OpenConstruct {
                close,
                head_indent,
                opener_shift: shift,
                shift: None,
                shift_limit: None,
            });
        }
    }
}

/// A top-level token after which operators form a new chain: the binding `=`,
/// the parts of a conditional, and the arrow of a lambda or match arm.
fn starts_operator_segment(
    position: usize,
    token: &Token,
    equals: Option<usize>,
    before_equals: bool,
) -> bool {
    Some(position) == equals
        || matches!(
            token.kind,
            TokenKind::KeywordIf | TokenKind::KeywordThen | TokenKind::KeywordElse
        )
        || token.kind == TokenKind::OperatorArrow && !before_equals
}

/// Whether the rest of the operator chain from `position` fits on the current
/// line. The chain ends before the next top-level `else`, or after the next
/// top-level `then`, which stays on the condition's line. A segment that already
/// holds an expanded group spans several lines, so its operators keep breaking.
#[allow(clippy::too_many_arguments)]
fn operator_segment_fits(
    segment_start: usize,
    position: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    expanded: &HashSet<usize>,
    current_width: usize,
    line_width: usize,
) -> bool {
    let mut depth = 0usize;
    let mut end = indices.len();
    for (at, index) in indices.iter().copied().enumerate().skip(segment_start) {
        let kind = tokens[index].kind;
        if !angles.contains(&index) {
            if is_open_delimiter(kind) {
                depth += 1;
            } else if is_close_delimiter(kind) {
                depth = depth.saturating_sub(1);
            }
        }
        // Only a chain of `&&` and `||` stays on one line. A pipeline or a
        // custom operator chain keeps one step per line once it breaks, and the
        // variants of a type declaration keep one variant per line.
        if depth == 0
            && !angles.contains(&index)
            && (is_breakable_operator(&tokens[index])
                || starts_composite_operator(at, indices, tokens))
            && kind != TokenKind::OperatorLogical
        {
            return false;
        }
        if at < position {
            continue;
        }
        if depth == 0 && kind == TokenKind::KeywordThen {
            end = at + 1;
            break;
        }
        if depth == 0 && kind == TokenKind::KeywordElse {
            end = at;
            break;
        }
    }
    if expanded
        .iter()
        .any(|open| (segment_start..end).contains(open))
    {
        return false;
    }
    current_width + 1 + display_width(&render_flat(&indices[position..end], tokens, angles))
        <= line_width
}

/// A group can span lines while individual pipelines still fit. Count the
/// trailing comma on the item's line, but not the closing delimiter.
#[allow(clippy::too_many_arguments)]
fn mark_pipeline_breaks(
    open: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    local: &LocalDelimiters,
    room: usize,
    breaks: &mut HashSet<usize>,
) {
    let Some(close) = local.matching_position(open) else {
        return;
    };
    let mut start = open + 1;
    let mut steps = Vec::new();
    for at in start..=close {
        if local.depth(at) != local.depth(open) + 1 {
            continue;
        }
        let index = indices[at];
        match tokens[index].kind {
            TokenKind::OperatorPipeline => steps.push(at),
            TokenKind::PunctuationComma if delimiters.separates_type_arguments(index) => continue,
            kind if kind == TokenKind::PunctuationComma || at == close => {
                let end = at + usize::from(at != close);
                if !steps.is_empty()
                    && display_width(&render_flat(&indices[start..end], tokens, angles)) > room
                {
                    breaks.extend(steps.iter().copied());
                }
                steps.clear();
                start = at + 1;
            }
            _ => {}
        }
    }
}

fn mark_expanded_groups(
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    local: &LocalDelimiters,
    base_indent: usize,
    line_width: usize,
    expanded: &mut HashSet<usize>,
) {
    // A header that fits up to its `=` keeps its groups on that line, however
    // long the right side is.
    let fitting_header = top_level_equals(indices, tokens, angles).filter(|equals| {
        display_width(&render_flat(&indices[..=*equals], tokens, angles)) + base_indent * 2
            <= line_width
    });
    for position in 0..indices.len() {
        let local_close = local.matching_position(position);
        let global_open = indices[position];
        let global_close = delimiters.matching(global_open);
        let record_like = tokens[indices[position]].kind == TokenKind::PunctuationBraceLeft
            && is_record_like_brace(indices[position], tokens, angles);
        let member_body = tokens[indices[position]].kind == TokenKind::PunctuationBraceLeft
            && member_body_for_open(indices[position], tokens, angles).is_some();
        let paren = tokens[global_open].kind == TokenKind::PunctuationParenLeft;
        let application_or_pipeline_group = (paren
            || matches!(
                tokens[global_open].kind,
                TokenKind::PunctuationSquareLeft | TokenKind::PunctuationListLeft
            ))
            && local_close.is_some_and(|close| {
                (position + 1..close).any(|current| {
                    let previous = indices[current - 1];
                    let current_index = indices[current];
                    let next = indices.get(current + 1).copied();
                    paren && is_application_boundary(previous, current_index, next, tokens, angles)
                        || tokens[current_index].kind == TokenKind::OperatorPipeline
                            && delimiters.enclosing(current_index) == Some(global_open)
                })
            });
        if local_close.is_none() && record_like {
            if let Some(close) = global_close {
                let group = significant_indices(tokens, global_open, close + 1);
                let prefix = render_flat(&indices[..position], tokens, angles);
                let width = display_width(&prefix)
                    + usize::from(!prefix.is_empty())
                    + display_width(&render_flat(&group, tokens, angles))
                    + base_indent * 2;
                if width > line_width {
                    expanded.insert(position);
                }
            }
            continue;
        }
        let Some(close) = local_close else {
            continue;
        };
        let opens_lone_field = delimiters.lone_field_open(indices[position])
            && lone_field_opens(
                position,
                close,
                indices,
                tokens,
                angles,
                local,
                base_indent,
                line_width,
            );
        if close <= position
            || !member_body && fitting_header.is_some_and(|equals| close < equals)
            || (!record_like
                && !member_body
                && !application_or_pipeline_group
                && !opens_lone_field
                && !local.has_direct_comma(position, close, indices, tokens, angles))
        {
            continue;
        }
        // A nested item keeps its comma on the line with its closing delimiter.
        let trailing_comma = local.depth(position) > 0
            && indices.get(close + 1).is_some_and(|next| {
                tokens[*next].kind == TokenKind::PunctuationComma
                    && !delimiters.separates_type_arguments(*next)
            });
        let group_width = if paren && (application_or_pipeline_group || local.depth(position) == 0)
        {
            display_width(&render_flat(&indices[position..=close], tokens, angles))
        } else {
            group_line_width(position, close, indices, tokens, angles, local)
        };
        let rhs_continuation = top_level_equals(indices, tokens, angles).is_some_and(|equals| {
            equals < position
                && display_width(&render_flat(&indices[..=equals], tokens, angles))
                    + base_indent * 2
                    > line_width
        });
        let group_is_long = group_width
            + (base_indent + local.depth(position) + usize::from(rhs_continuation)) * 2
            + usize::from(trailing_comma)
            > line_width;
        if member_body || group_is_long {
            expanded.insert(position);
        }
    }
}

/// Whether a record of one field without a type name may open. It does when it
/// does not fit a line of its own, together with the names no line break can
/// follow, and when nothing before it can break. Otherwise the line breaks
/// around it.
#[allow(clippy::too_many_arguments)]
fn lone_field_opens(
    position: usize,
    close: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    local: &LocalDelimiters,
    base_indent: usize,
    line_width: usize,
) -> bool {
    let kind = |position: usize| tokens[indices[position]].kind;
    let mut start = position;
    while start > 0
        && matches!(
            kind(start - 1),
            TokenKind::IdentifierLower
                | TokenKind::IdentifierUpper
                | TokenKind::PunctuationDot
                | TokenKind::PunctuationColon
        )
    {
        start -= 1;
    }
    // No line break follows the arrow of a lambda or a match arm.
    if start > 0 && kind(start - 1) == TokenKind::OperatorArrow {
        let depth = local.depth(position);
        let lambda = (0..start).rev().find(|current| {
            tokens[indices[*current]].raw == "\\" && local.depth(*current) == depth
        });
        let signature = indices[..start]
            .iter()
            .any(|index| tokens[*index].raw == "fn");
        match lambda {
            Some(lambda) => start = lambda,
            None if !signature => start = 0,
            None => {}
        }
    }
    let own_line = display_width(&render_flat(&indices[start..=close], tokens, angles))
        + (base_indent + local.depth(position).max(1)) * 2;
    // A line break after `=` comes before a call, not before a record or a
    // lambda.
    let follows_equals = start > 0
        && kind(start - 1) == TokenKind::OperatorEquals
        && (start == position || tokens[indices[start]].raw == "\\");
    follows_equals || own_line > line_width
}

fn group_line_width(
    open: usize,
    close: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    local: &LocalDelimiters,
) -> usize {
    if tokens[indices[open]].kind == TokenKind::PunctuationBraceLeft
        && is_record_like_brace(indices[open], tokens, angles)
    {
        // The body of a struct belongs to the whole header before it.
        if local.depth(open) == 0
            && indices[..open]
                .iter()
                .any(|index| tokens[*index].raw == "struct")
        {
            return display_width(&render_flat(&indices[..=close], tokens, angles));
        }
        let mut start = open;
        while start > 0
            && matches!(
                tokens[indices[start - 1]].kind,
                TokenKind::IdentifierLower | TokenKind::IdentifierUpper | TokenKind::PunctuationDot
            )
        {
            start -= 1;
        }
        let record_start = start;
        let start = match start
            .checked_sub(1)
            .map(|position| &tokens[indices[position]])
        {
            Some(token)
                if matches!(
                    token.kind,
                    TokenKind::OperatorEquals | TokenKind::OperatorArrow
                ) =>
            {
                (0..start)
                    .rev()
                    .find(|position| {
                        tokens[indices[*position]].kind == TokenKind::PunctuationBraceLeft
                            && member_body_for_open(indices[*position], tokens, angles).is_some()
                    })
                    .map_or(0, |position| position + 1)
            }
            Some(token) if token.kind == TokenKind::PunctuationColon => (0..start - 1)
                .rev()
                .find(|position| {
                    let kind = tokens[indices[*position]].kind;
                    kind == TokenKind::PunctuationComma
                        && local.depth(*position) == local.depth(open)
                        || local.depth(*position) + 1 == local.depth(open)
                            && is_open_delimiter(kind)
                })
                .map_or(0, |position| position + 1),
            _ => record_start,
        };
        return display_width(&render_flat(&indices[start..=close], tokens, angles));
    }

    if local.depth(open) == 0 {
        return display_width(&render_flat(indices, tokens, angles));
    }

    let depth = local.depth(open);
    let start = (0..open)
        .rev()
        .find(|position| {
            let kind = tokens[indices[*position]].kind;
            kind == TokenKind::PunctuationComma && local.depth(*position) == depth
                || local.depth(*position) + 1 == depth
                    && matches!(
                        kind,
                        TokenKind::PunctuationBraceLeft
                            | TokenKind::PunctuationSquareLeft
                            | TokenKind::PunctuationListLeft
                    )
        })
        .map_or(0, |position| position + 1);
    display_width(&render_flat(&indices[start..=close], tokens, angles))
}

fn is_structural_expression_start(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::KeywordIf
            | TokenKind::KeywordMatch
            | TokenKind::KeywordDo
            | TokenKind::PunctuationBraceLeft
    )
}

fn is_application_boundary(
    previous: usize,
    current: usize,
    next: Option<usize>,
    tokens: &[Token],
    angles: &HashSet<usize>,
) -> bool {
    let left = &tokens[previous];
    let right = &tokens[current];
    if angles.contains(&previous) || angles.contains(&current) {
        return false;
    }
    let empty_unit = right.kind == TokenKind::PunctuationParenLeft
        && next.is_some_and(|next| tokens[next].kind == TokenKind::PunctuationParenRight);
    let record_constructor = right.kind == TokenKind::PunctuationBraceLeft
        && matches!(
            left.kind,
            TokenKind::IdentifierLower | TokenKind::IdentifierUpper
        )
        && brace_has_direct_field(current, tokens);
    !empty_unit
        && !record_constructor
        && !starts_index(left, right)
        && ends_application_atom(left.kind)
        && starts_application_atom(right)
}

fn continues_operator_spelling(previous: usize, current: usize, tokens: &[Token]) -> bool {
    is_operator(tokens[previous].kind)
        && is_operator(tokens[current].kind)
        && tokens[previous].end == tokens[current].start
}

fn starts_composite_operator(position: usize, indices: &[usize], tokens: &[Token]) -> bool {
    let Some(next) = indices.get(position + 1).copied() else {
        return false;
    };
    let current = indices[position];
    tokens[current].end == tokens[next].start
        && (is_operator(tokens[current].kind) || tokens[current].raw == "<")
        && is_operator(tokens[next].kind)
}

fn application_atom_width(
    position: usize,
    index: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    local: &LocalDelimiters,
    expanded: &HashSet<usize>,
) -> usize {
    if is_open_delimiter(tokens[index].kind)
        && !angles.contains(&index)
        && !expanded.contains(&position)
    {
        if let Some(close) = local.matching_position(position) {
            return display_width(&render_flat(&indices[position..=close], tokens, angles));
        }
    }
    display_width(tokens[index].raw.trim_end())
}

/// Whether `right` is the bracket of an index such as `values[0]`. With a space
/// or a line break before it, the bracket would be an argument instead.
fn starts_index(left: &Token, right: &Token) -> bool {
    right.kind == TokenKind::PunctuationSquareLeft
        && left.end == right.start
        && ends_application_atom(left.kind)
}

fn ends_application_atom(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::IdentifierLower
            | TokenKind::IdentifierUpper
            | TokenKind::LiteralBoolean
            | TokenKind::LiteralFloat
            | TokenKind::LiteralInteger
            | TokenKind::LiteralChar
            | TokenKind::LiteralString
            | TokenKind::LiteralTemplate
            | TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight
    )
}

fn starts_application_atom(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::IdentifierLower
            | TokenKind::IdentifierUpper
            | TokenKind::LiteralBoolean
            | TokenKind::LiteralFloat
            | TokenKind::LiteralInteger
            | TokenKind::LiteralChar
            | TokenKind::LiteralString
            | TokenKind::LiteralTemplate
            | TokenKind::OperatorLambda
            | TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationListLeft
            | TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationSquareLeft
    ) || is_prefix_operator_token(token)
}

fn is_prefix_operator_token(token: &Token) -> bool {
    matches!(
        (token.kind, token.raw.as_str()),
        (TokenKind::OperatorArithmetic, "-" | "*") | (TokenKind::OperatorCustom, "!")
    )
}

fn structural_rhs_break(
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
) -> Option<usize> {
    let mut depth = 0usize;
    for (position, pair) in indices.windows(2).enumerate() {
        let index = pair[0];
        if !angles.contains(&index) {
            let kind = tokens[index].kind;
            if is_open_delimiter(kind) {
                depth += 1;
            } else if is_close_delimiter(kind) {
                depth = depth.saturating_sub(1);
            }
        }
        if depth == 0
            && matches!(
                tokens[index].kind,
                TokenKind::OperatorEquals | TokenKind::OperatorArrow
            )
            && is_structural_expression_start(tokens[pair[1]].kind)
            && !(tokens[pair[1]].kind == TokenKind::PunctuationBraceLeft
                && brace_has_direct_field(pair[1], tokens))
        {
            return Some(position);
        }
    }
    None
}

fn is_callable_header(indices: &[usize], tokens: &[Token]) -> bool {
    indices
        .iter()
        .any(|index| tokens[*index].kind == TokenKind::KeywordFn)
        || indices
            .iter()
            .map(|index| &tokens[*index])
            .find(|token| {
                token.kind != TokenKind::LiteralString
                    && !matches!(token.raw.as_str(), "pub" | "deprecated" | "since")
            })
            .is_some_and(|token| token.raw == "operator")
}

/// Whether the top-level token at `position` of a signature starts a parameter
/// that follows another one without `->`, or an item after the first of a
/// `with` or `where` clause.
fn starts_signature_item(
    position: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
) -> bool {
    let Some(previous) = position.checked_sub(1).map(|previous| indices[previous]) else {
        return false;
    };
    if tokens[previous].kind == TokenKind::PunctuationComma {
        return !delimiters.separates_type_arguments(previous);
    }
    let names_a_parameter = |at: usize| {
        indices
            .get(at + 1)
            .is_some_and(|next| tokens[*next].kind == TokenKind::PunctuationColon)
    };
    let ends_a_type = ends_application_atom(tokens[previous].kind)
        || angles.contains(&previous) && tokens[previous].raw == ">";
    ends_a_type
        && names_a_parameter(position)
        // The first parameter stays with the name of the function.
        && indices[..position]
            .iter()
            .any(|index| tokens[*index].kind == TokenKind::PunctuationColon)
}

/// Width of the signature segment starting at a top-level `->` up to the next
/// top-level signature break point (`->`, `with`, `fails`, `where`) or the end
/// of the signature (including `=` when present). Stops at an expanded group's
/// opening delimiter so a multi-line parameter type only measures its head.
fn signature_arrow_segment_width(
    position: usize,
    signature_end: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
    expanded: &HashSet<usize>,
) -> usize {
    let mut depth = 0usize;
    let mut end = signature_end + 1;
    for at in position + 1..=signature_end {
        let index = indices[at];
        if angles.contains(&index) {
            continue;
        }
        let kind = tokens[index].kind;
        if is_open_delimiter(kind) {
            if depth == 0 && expanded.contains(&at) {
                end = at + 1;
                break;
            }
            depth += 1;
        } else if is_close_delimiter(kind) {
            depth = depth.saturating_sub(1);
        } else if depth == 0
            && (kind == TokenKind::OperatorArrow
                || matches!(kind, TokenKind::KeywordWith | TokenKind::KeywordFails)
                || tokens[index].raw == "where"
                || starts_signature_item(at, indices, tokens, angles, delimiters))
        {
            end = at;
            break;
        }
    }
    display_width(&render_flat(&indices[position..end], tokens, angles))
}

fn rhs_segment_width(
    rhs: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    signature_needs_breaking: bool,
) -> usize {
    let start = rhs_segment_start(rhs, indices, tokens, angles, signature_needs_breaking);
    display_width(&render_flat(&indices[start..], tokens, angles))
}

fn rhs_segment_start(
    rhs: usize,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    signature_needs_breaking: bool,
) -> usize {
    let mut start = 0;
    if signature_needs_breaking {
        let mut depth = 0usize;
        for position in 0..rhs.saturating_sub(1) {
            let index = indices[position];
            if angles.contains(&index) {
                continue;
            }
            let kind = tokens[index].kind;
            if is_open_delimiter(kind) {
                depth += 1;
            } else if is_close_delimiter(kind) {
                depth = depth.saturating_sub(1);
            } else if depth == 0
                && (kind == TokenKind::OperatorArrow
                    || matches!(kind, TokenKind::KeywordWith | TokenKind::KeywordFails)
                    || tokens[index].raw == "where")
            {
                start = position;
            }
        }
    }
    start
}

fn brace_has_direct_field(open: usize, tokens: &[Token]) -> bool {
    let mut depth = 0usize;
    for token in tokens.iter().skip(open) {
        if token.kind == TokenKind::PunctuationBraceLeft {
            depth += 1;
            continue;
        }
        if token.kind == TokenKind::PunctuationBraceRight {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return false;
            }
            continue;
        }
        if depth == 1
            && matches!(
                token.kind,
                TokenKind::PunctuationColon | TokenKind::PunctuationComma
            )
        {
            return true;
        }
    }
    false
}

struct LineWriter<'a> {
    lines: Vec<String>,
    current: String,
    current_indent: usize,
    previous: Option<usize>,
    tokens: &'a [Token],
    angles: &'a HashSet<usize>,
    /// Where each written token landed.
    places: &'a mut HashMap<usize, Place>,
    /// The delimiters open at the current token, innermost last, each with
    /// whether it is a block brace.
    open_delimiters: Vec<(usize, bool)>,
    /// Where a later run reads the written lines as separate logical lines.
    splits: &'a mut Splits,
    /// The innermost block brace the last line break fell inside, recorded
    /// once a token follows the break.
    pending_block: Option<usize>,
}

impl<'a> LineWriter<'a> {
    fn new(
        indent: usize,
        tokens: &'a [Token],
        angles: &'a HashSet<usize>,
        places: &'a mut HashMap<usize, Place>,
        splits: &'a mut Splits,
    ) -> Self {
        Self {
            lines: Vec::new(),
            current: "  ".repeat(indent),
            current_indent: indent,
            previous: None,
            tokens,
            angles,
            places,
            open_delimiters: Vec::new(),
            splits,
            pending_block: None,
        }
    }

    fn push(&mut self, index: usize) {
        if let Some(previous) = self.previous {
            if needs_space(previous, index, self.tokens, self.angles) {
                self.current.push(' ');
            }
        }
        self.splits.blocks.extend(self.pending_block.take());
        self.current.push_str(self.tokens[index].raw.trim_end());
        let place = Place {
            indent: self.current_indent,
            starts_line: self.previous.is_none(),
        };
        self.places.insert(index, place);
        self.previous = Some(index);
    }

    fn break_line(&mut self, indent: usize) {
        if self.previous.is_none()
            || indent == self.current_indent && self.current.trim().is_empty()
        {
            self.current_indent = indent;
            self.current = "  ".repeat(indent);
            return;
        }
        // A later run joins the lines of a group back into one line, and a
        // `;` ends a statement anyway. Directly inside a block, though, the
        // break would end a statement that goes on. Deeper inside, it puts the
        // block on several lines, so its braces need lines of their own.
        let block = self.open_delimiters.iter().rposition(|(_, block)| *block);
        if let Some(position) = block {
            let directly_inside = position + 1 == self.open_delimiters.len();
            let after_semicolon = self.previous.is_some_and(|previous| {
                self.tokens[previous].kind == TokenKind::PunctuationSemicolon
            });
            if !(directly_inside && after_semicolon) {
                self.pending_block = Some(self.open_delimiters[position].0);
            }
        }
        let line = std::mem::replace(&mut self.current, "  ".repeat(indent));
        self.lines.push(line.trim_end().to_owned());
        self.current_indent = indent;
        self.previous = None;
    }

    fn current_width(&self) -> usize {
        display_width(&self.current)
    }

    fn projected_width_by(&self, token_width: usize, index: usize) -> usize {
        self.current_width()
            + usize::from(
                self.previous
                    .is_some_and(|previous| needs_space(previous, index, self.tokens, self.angles)),
            )
            + token_width
    }

    fn finish(mut self) -> Vec<String> {
        if self.previous.is_some() {
            self.lines.push(self.current.trim_end().to_owned());
        }
        self.lines
    }
}

fn render_flat(indices: &[usize], tokens: &[Token], angles: &HashSet<usize>) -> String {
    let mut result = String::new();
    let mut previous = None;
    for index in indices.iter().copied() {
        if let Some(previous) = previous {
            if needs_space(previous, index, tokens, angles) {
                result.push(' ');
            }
        }
        result.push_str(tokens[index].raw.trim_end());
        previous = Some(index);
    }
    result
}

fn needs_space(previous: usize, current: usize, tokens: &[Token], angles: &HashSet<usize>) -> bool {
    let left = &tokens[previous];
    let right = &tokens[current];
    if starts_index(left, right) || marks_optional_field(current, tokens) {
        return false;
    }
    if is_operator(left.kind) && is_operator(right.kind) && left.end == right.start {
        return false;
    }
    if in_callback_lifetime(previous, current, tokens) {
        return false;
    }
    if right.kind == TokenKind::TriviaComment {
        return true;
    }
    if angles.contains(&current) && right.raw == "<" {
        return false;
    }
    if angles.contains(&current) && right.raw == ">" {
        return false;
    }
    if angles.contains(&previous) && left.raw == "<" {
        return false;
    }
    if right.kind == TokenKind::PunctuationBraceRight {
        return left.kind != TokenKind::PunctuationBraceLeft;
    }
    if matches!(
        right.kind,
        TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight
            | TokenKind::PunctuationComma
            | TokenKind::PunctuationColon
            | TokenKind::PunctuationDot
            | TokenKind::PunctuationSemicolon
    ) {
        return false;
    }
    if left.kind == TokenKind::PunctuationBraceLeft {
        return right.kind != TokenKind::PunctuationBraceRight;
    }
    if matches!(
        left.kind,
        TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationSquareLeft
            | TokenKind::PunctuationListLeft
            | TokenKind::PunctuationDot
            | TokenKind::OperatorLambda
            | TokenKind::PunctuationEllipsis
    ) {
        return false;
    }
    if matches!(
        left.kind,
        TokenKind::PunctuationComma | TokenKind::PunctuationColon | TokenKind::PunctuationSemicolon
    ) {
        return true;
    }
    if is_prefix_operator(left, previous, tokens, angles) {
        return false;
    }
    if is_operator(left.kind) || is_operator(right.kind) {
        return true;
    }
    true
}

/// Whether the token is the `?` or `?:` after a field name of a record type or
/// pattern. `?:` can also be a custom operator between two values.
fn marks_optional_field(index: usize, tokens: &[Token]) -> bool {
    if !matches!(tokens[index].raw.as_str(), "?" | "?:") {
        return false;
    }
    let mut code = tokens[..index]
        .iter()
        .rev()
        .filter(|token| !is_trivia(token.kind));
    let field = code
        .next()
        .is_some_and(|token| token.kind == TokenKind::IdentifierLower);
    if !field {
        return false;
    }
    let mut code = code.peekable();
    if code.peek().is_none_or(|token| {
        !matches!(
            token.kind,
            TokenKind::PunctuationBraceLeft | TokenKind::PunctuationComma
        )
    }) {
        return false;
    }
    let mut depth = 0usize;
    for token in code {
        match token.kind {
            TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight
            | TokenKind::PunctuationBraceRight => depth += 1,
            kind if is_open_delimiter(kind) => {
                if depth == 0 {
                    return kind == TokenKind::PunctuationBraceLeft;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    false
}

/// Whether both tokens belong to `during-call` or `until-settled` in front of
/// a foreign parameter's type. The keyword is read only without spaces.
fn in_callback_lifetime(previous: usize, current: usize, tokens: &[Token]) -> bool {
    if current != previous + 1 {
        return false;
    }
    let first = if tokens[current].raw == "-" {
        Some(previous)
    } else {
        previous.checked_sub(1)
    };
    let Some(first) = first else {
        return false;
    };
    let Some([word, dash, last]) = tokens.get(first..first + 3) else {
        return false;
    };
    matches!(
        (word.raw.as_str(), dash.raw.as_str(), last.raw.as_str()),
        ("during", "-", "call") | ("until", "-", "settled")
    ) && tokens[..first]
        .iter()
        .rev()
        .find(|token| !is_trivia(token.kind))
        .is_some_and(|token| token.kind == TokenKind::PunctuationColon)
}

fn is_prefix_operator(
    token: &Token,
    index: usize,
    tokens: &[Token],
    angles: &HashSet<usize>,
) -> bool {
    if angles.contains(&index) {
        return false;
    }
    if !matches!(
        (token.kind, token.raw.as_str()),
        (TokenKind::OperatorArithmetic, "-" | "*") | (TokenKind::OperatorCustom, "!")
    ) {
        return false;
    }
    let previous = tokens[..index]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, token)| !is_trivia(token.kind));
    previous.is_none_or(|(_, previous)| {
        is_open_delimiter(previous.kind)
            || previous.kind == TokenKind::PunctuationComma
            || is_operator(previous.kind)
            || matches!(
                previous.kind,
                TokenKind::KeywordThen | TokenKind::KeywordElse | TokenKind::KeywordLet
            )
    })
}

fn is_operator(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::OperatorArrow
            | TokenKind::OperatorArithmetic
            | TokenKind::OperatorApply
            | TokenKind::OperatorAssignment
            | TokenKind::OperatorBind
            | TokenKind::OperatorComparison
            | TokenKind::OperatorLogical
            | TokenKind::OperatorEquals
            | TokenKind::OperatorPipeline
            | TokenKind::OperatorRangeExclusive
            | TokenKind::OperatorRangeInclusive
            | TokenKind::OperatorCustom
    )
}

fn is_breakable_operator(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::OperatorPipeline
            | TokenKind::OperatorApply
            | TokenKind::OperatorCustom
            | TokenKind::OperatorLogical
    )
}

fn is_trailing_operator(token: &Token) -> bool {
    is_operator(token.kind)
        && !matches!(
            (token.kind, token.raw.as_str()),
            (TokenKind::OperatorArithmetic, "-" | "*") | (TokenKind::OperatorCustom, "!")
        )
}

fn is_leading_operator(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::OperatorPipeline
            | TokenKind::OperatorApply
            | TokenKind::OperatorCustom
            | TokenKind::OperatorArithmetic
            | TokenKind::OperatorComparison
            | TokenKind::OperatorLogical
    ) && !matches!(token.raw.as_str(), "-" | "*" | "!")
}

fn top_level_equals(indices: &[usize], tokens: &[Token], angles: &HashSet<usize>) -> Option<usize> {
    let mut depth = 0usize;
    for (position, index) in indices.iter().copied().enumerate() {
        if angles.contains(&index) {
            continue;
        }
        let kind = tokens[index].kind;
        if is_open_delimiter(kind) {
            depth += 1;
        } else if is_close_delimiter(kind) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && kind == TokenKind::OperatorEquals {
            return Some(position);
        }
    }
    None
}

/// The `<` and `>` that enclose type parameters or type arguments. Every other
/// `<` and `>` compares.
fn angle_tokens(tokens: &[Token]) -> HashSet<usize> {
    // A comment may follow the `<`, so the tokens around it are code.
    let significant: Vec<_> = (0..tokens.len())
        .filter(|index| is_code(&tokens[*index]))
        .collect();
    let mut angles = HashSet::new();
    for (position, index) in significant.iter().copied().enumerate() {
        if tokens[index].raw != "<" {
            continue;
        }
        if let Some(close) = type_list_close(position, tokens, &significant) {
            if encloses_types(position, close, tokens, &significant) {
                angles.insert(index);
                angles.insert(significant[close]);
            }
        }
    }
    angles
}

/// The position of the `>` that closes the types after the `<` at `open`, or
/// `None` when something that no type holds comes first.
fn type_list_close(open: usize, tokens: &[Token], significant: &[usize]) -> Option<usize> {
    // `<.>` and `<:>` are operator symbols.
    let first = &tokens[*significant.get(open + 1)?];
    if !matches!(
        first.kind,
        TokenKind::IdentifierLower
            | TokenKind::IdentifierUpper
            | TokenKind::Wildcard
            | TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationBraceLeft
    ) {
        return None;
    }
    let mut angle_depth = 0usize;
    let mut groups = 0usize;
    for (position, index) in significant.iter().copied().enumerate().skip(open) {
        let token = &tokens[index];
        match token.kind {
            TokenKind::OperatorComparison if token.raw == "<" => angle_depth += 1,
            TokenKind::OperatorComparison if token.raw == ">" => {
                angle_depth -= 1;
                if angle_depth == 0 {
                    return (groups == 0).then_some(position);
                }
            }
            TokenKind::PunctuationParenLeft | TokenKind::PunctuationBraceLeft => groups += 1,
            TokenKind::PunctuationParenRight | TokenKind::PunctuationBraceRight => {
                groups = groups.checked_sub(1)?;
            }
            TokenKind::IdentifierLower
            | TokenKind::IdentifierUpper
            | TokenKind::Wildcard
            | TokenKind::OperatorArrow
            | TokenKind::PunctuationColon
            | TokenKind::PunctuationComma
            | TokenKind::PunctuationDot => {}
            // The lexer reads the `?:` of an optional field as one symbol.
            _ if matches!(token.raw.as_str(), "&" | "?" | "?:") => {}
            _ => return None,
        }
    }
    None
}

/// Whether the `<` at `open` starts types. In an expression a type argument
/// touches its name, so `f<Int>` applies and `a < B` compares. A declared name
/// and a type may have a space before the `<`.
fn encloses_types(open: usize, close: usize, tokens: &[Token], significant: &[usize]) -> bool {
    let code = |position: usize| significant.get(position).map(|index| &tokens[*index]);
    let Some(previous) = open.checked_sub(1).and_then(code) else {
        return false;
    };
    if previous.end == tokens[significant[open]].start {
        return true;
    }
    let declares = matches!(previous.raw.as_str(), "impl" | "instance")
        || open
            .checked_sub(2)
            .and_then(code)
            .is_some_and(|keyword| keyword.kind == TokenKind::KeywordFn)
        || (2..=4).any(|back| {
            open.checked_sub(back)
                .and_then(code)
                .is_some_and(|keyword| keyword.raw == "operator")
        });
    if declares {
        return true;
    }
    // `(A < B, C > d)` holds two comparisons: no value follows a type on the
    // same line, but a body or a clause can.
    let same_line_value = significant.get(close + 1).is_some_and(|next| {
        starts_application_atom(&tokens[*next])
            && tokens[*next].kind != TokenKind::PunctuationBraceLeft
            && !matches!(tokens[*next].raw.as_str(), "where" | "deriving")
            && !tokens[significant[close]..*next]
                .iter()
                .any(|token| token.kind == TokenKind::TriviaNewline)
    });
    previous.kind == TokenKind::IdentifierUpper && !same_line_value
}

#[derive(Default)]
pub(super) struct Delimiters {
    matching: Vec<Option<usize>>,
    joinable: HashSet<usize>,
    match_bodies: HashSet<usize>,
    branch_depth: Vec<usize>,
    /// Braces of records with one field and no type name before them.
    lone_fields: HashSet<usize>,
    /// The innermost delimiter open around each token.
    enclosing: Vec<Option<usize>>,
    /// Opening delimiters with a comment anywhere before their closer.
    commented: HashSet<usize>,
    /// The commas directly inside `<` and `>`, which are no delimiters.
    type_argument_commas: HashSet<usize>,
    /// The first token of each item, and the closer, of the groups that hold a
    /// block on several lines.
    group_line_starts: HashSet<usize>,
    /// The first items and the closing braces of the statement blocks that are
    /// on several lines.
    block_line_starts: HashSet<usize>,
    /// The `<-` of each `for`, which always continues its header.
    for_binds: HashSet<usize>,
    // A result alone has no statement boundary inside its expression.
    results: HashSet<usize>,
}

impl Delimiters {
    fn new(
        tokens: &[Token],
        angles: &HashSet<usize>,
        match_body_braces: &HashSet<usize>,
        declaration_starts: &HashSet<usize>,
    ) -> Self {
        let mut matching = vec![None; tokens.len()];
        let mut enclosing = vec![None; tokens.len()];
        let mut commented = HashSet::new();
        let mut type_argument_commas = HashSet::new();
        let mut stack: Vec<usize> = Vec::new();
        // The delimiters around each `<` that is still open.
        let mut open_angles: Vec<usize> = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            // A delimiter that an earlier declaration left open is not around
            // this one.
            if declaration_starts.contains(&index) {
                stack.clear();
                open_angles.clear();
            }
            enclosing[index] = stack.last().copied();
            if angles.contains(&index) {
                if token.raw == "<" {
                    open_angles.push(stack.len());
                } else {
                    open_angles.pop();
                }
            } else if token.kind == TokenKind::PunctuationComma
                && open_angles.last() == Some(&stack.len())
            {
                type_argument_commas.insert(index);
            }
            if token.kind == TokenKind::TriviaComment {
                commented.extend(stack.iter().copied());
            } else if is_open_delimiter(token.kind) {
                stack.push(index);
            } else if is_close_delimiter(token.kind) {
                let Some(open) = stack.pop() else {
                    continue;
                };
                if delimiters_match(tokens[open].kind, token.kind) {
                    matching[open] = Some(index);
                    matching[index] = Some(open);
                }
            }
        }

        let lone_fields = lone_field_braces(tokens, &matching, angles, match_body_braces);
        let mut joinable = HashSet::new();
        for (open, close) in matching.iter().enumerate().filter_map(|(open, close)| {
            close
                .filter(|close| *close > open)
                .map(|close| (open, close))
        }) {
            let kind = tokens[open].kind;
            if !match_body_braces.contains(&open)
                && (!matches!(kind, TokenKind::PunctuationBraceLeft)
                    || has_direct_comma_in_range(open, close, tokens, &matching, angles)
                    || lone_fields.contains(&open)
                    || is_record_like_brace(open, tokens, angles))
            {
                joinable.insert(open);
            }
        }
        let significant = significant_indices(tokens, 0, tokens.len());
        let mut branch_depth = vec![0; tokens.len()];
        for (position, index) in significant.iter().copied().enumerate() {
            if tokens[index].kind != TokenKind::PunctuationColon {
                continue;
            }
            let Some(rhs) = significant.get(position + 1).copied() else {
                continue;
            };
            if !matches!(
                tokens[rhs].kind,
                TokenKind::KeywordMatch | TokenKind::KeywordDo | TokenKind::PunctuationBraceLeft
            ) {
                continue;
            }
            let Some(open) = significant[position + 1..]
                .iter()
                .copied()
                .find(|candidate| tokens[*candidate].kind == TokenKind::PunctuationBraceLeft)
            else {
                continue;
            };
            let Some(close) = matching[open] else {
                continue;
            };
            for depth in branch_depth.iter_mut().take(close + 1).skip(open + 1) {
                *depth += 1;
            }
        }

        Self {
            matching,
            joinable,
            lone_fields,
            match_bodies: match_body_braces.clone(),
            branch_depth,
            enclosing,
            commented,
            type_argument_commas,
            group_line_starts: HashSet::new(),
            block_line_starts: HashSet::new(),
            for_binds: HashSet::new(),
            results: HashSet::new(),
        }
    }

    /// The groups to open because an item holds a block on several lines,
    /// whichever lines the source put the items on. Gives the outermost group
    /// around each block. Opening it may let the block fit on a line, and so
    /// decides whether the next one opens.
    fn groups_around_blocks(
        &self,
        lines: &[LogicalLine],
        tokens: &[Token],
        angles: &HashSet<usize>,
    ) -> HashSet<usize> {
        let mut groups = HashSet::new();
        for line in lines {
            let LogicalLine::Content(indices) = line else {
                continue;
            };
            // Only a line break directly inside a block has to stay.
            let mut inside = self
                .enclosing(indices[0])
                .filter(|open| !self.joinable_open(*open));
            let mut outermost = None;
            while let Some(open) = inside.and_then(|open| self.enclosing(open)) {
                inside = Some(open);
                // A comment already keeps the lines of its group.
                if self.joinable_open(open)
                    && !self.opened_group(open)
                    && !self.contains_comment(open)
                    && self.matching(open).is_some_and(|close| {
                        has_direct_comma_in_range(open, close, tokens, &self.matching, angles)
                    })
                {
                    outermost = Some(open);
                }
            }
            groups.extend(outermost);
        }
        groups
    }

    /// Breaks any not-yet-broken block braces around `groups` onto their own
    /// lines. Returns `true` if any new line starts were added so the layout
    /// can retry before opening the inner groups.
    fn break_enclosing_blocks(&mut self, groups: &HashSet<usize>, tokens: &[Token]) -> bool {
        let mut changed = false;
        for &open in groups {
            let mut token = open;
            while let Some(outer) = self.enclosing(token) {
                if is_block_brace(outer, tokens, self) {
                    if let Some(outer_close) = self.matching(outer) {
                        if let Some(first) = (outer + 1..outer_close)
                            .find(|index| is_content(tokens, *index))
                            .filter(|first| tokens[*first].kind != TokenKind::TriviaComment)
                        {
                            changed |= self.block_line_starts.insert(first);
                        }
                        changed |= self.block_line_starts.insert(outer_close);
                    }
                }
                token = outer;
            }
        }
        changed
    }

    /// Starts a line at each item and at the closer of `groups`. A group inside
    /// another one waits, as it may fit on a line once that one is open.
    fn open_groups(&mut self, groups: HashSet<usize>, tokens: &[Token]) {
        for open in groups.iter().copied() {
            let mut outer = self.enclosing(open);
            while outer.is_some_and(|outer| !groups.contains(&outer)) {
                outer = outer.and_then(|outer| self.enclosing(outer));
            }
            if outer.is_some() {
                continue;
            }
            let Some(close) = self.matching(open) else {
                continue;
            };
            let mut after_separator = true;
            for index in significant_indices(tokens, open + 1, close) {
                if after_separator {
                    self.group_line_starts.insert(index);
                }
                after_separator = tokens[index].kind == TokenKind::PunctuationComma
                    && self.enclosing(index) == Some(open)
                    && !self.separates_type_arguments(index);
            }
            self.group_line_starts.insert(close);
        }
    }

    /// Whether the group that `open` starts holds a block on several lines.
    fn opened_group(&self, open: usize) -> bool {
        self.matching(open)
            .is_some_and(|close| self.group_line_starts.contains(&close))
    }

    /// A block with a line break anywhere between its braces is on several
    /// lines.
    fn contains_line_break(&self, open: usize, tokens: &[Token]) -> bool {
        self.matching(open).is_some_and(|close| {
            tokens[open..close]
                .iter()
                .any(|token| token.kind == TokenKind::TriviaNewline)
        })
    }

    /// Starts a line at the first item and at the closing brace of each body,
    /// wherever the source broke the line.
    fn start_lines_at_braces(&mut self, bodies: &HashSet<usize>, tokens: &[Token]) {
        for open in bodies.iter().copied() {
            if let Some(close) = self.matching(open) {
                let first = (open + 1..close)
                    .find(|index| is_content(tokens, *index))
                    .filter(|first| tokens[*first].kind != TokenKind::TriviaComment);
                self.block_line_starts.extend(first);
                self.block_line_starts.insert(close);
            }
        }
    }

    /// Whether `index` starts a line of an opened group.
    fn starts_group_line(&self, index: usize) -> bool {
        self.group_line_starts.contains(&index) || self.block_line_starts.contains(&index)
    }

    fn separates_type_arguments(&self, comma: usize) -> bool {
        self.type_argument_commas.contains(&comma)
    }

    pub fn matching(&self, index: usize) -> Option<usize> {
        self.matching.get(index).copied().flatten()
    }

    pub fn enclosing(&self, index: usize) -> Option<usize> {
        self.enclosing.get(index).copied().flatten()
    }

    fn contains_comment(&self, open: usize) -> bool {
        self.commented.contains(&open)
    }

    pub fn joinable_open(&self, index: usize) -> bool {
        self.joinable.contains(&index)
    }

    /// Whether the brackets that `open` starts stay on the lines of what they
    /// hold, as in `f (do {` and `})`. An opened group has lines of its own,
    /// and a comment keeps the lines of its group.
    fn hugs(&self, open: usize, tokens: &[Token]) -> bool {
        tokens[open].kind != TokenKind::PunctuationBraceLeft
            && self.joinable_open(open)
            && !self.opened_group(open)
            && !self.contains_comment(open)
    }

    fn lone_field_open(&self, index: usize) -> bool {
        self.lone_fields.contains(&index)
    }

    fn match_body_open(&self, index: usize) -> bool {
        self.match_bodies.contains(&index)
    }

    fn branch_depth(&self, index: usize) -> usize {
        self.branch_depth.get(index).copied().unwrap_or_default()
    }
}

/// The braces that hold one field and have no type name before them. A record
/// around a block, a `match` or a `do` is left out: a newline inside those ends
/// a statement or an arm, so its lines are not one logical line.
fn lone_field_braces(
    tokens: &[Token],
    matching: &[Option<usize>],
    angles: &HashSet<usize>,
    match_body_braces: &HashSet<usize>,
) -> HashSet<usize> {
    let mut lone_fields = HashSet::new();
    let mut ends_statements = Vec::new();
    // From the inside out: whether a brace is a block decides for the braces
    // around it.
    for open in (0..tokens.len()).rev() {
        if matches!(
            tokens[open].kind,
            TokenKind::KeywordMatch | TokenKind::KeywordDo
        ) {
            ends_statements.push(open);
            continue;
        }
        if tokens[open].kind != TokenKind::PunctuationBraceLeft {
            continue;
        }
        let Some(close) = matching[open] else {
            continue;
        };
        let empty = tokens[open + 1..close]
            .iter()
            .all(|token| is_trivia(token.kind));
        if empty
            || has_direct_comma_in_range(open, close, tokens, matching, angles)
            || is_record_like_brace(open, tokens, angles)
        {
            continue;
        }
        let after_do = tokens[..open]
            .iter()
            .rfind(|token| !is_trivia(token.kind))
            .is_some_and(|token| token.kind == TokenKind::KeywordDo);
        if !after_do && !match_body_braces.contains(&open) && starts_with_field(open, tokens) {
            if !ends_statements.iter().any(|index| *index < close) {
                lone_fields.insert(open);
            }
        } else {
            ends_statements.push(open);
        }
    }
    lone_fields
}

/// Whether an opening brace is followed by `name:` or `name?:`.
fn starts_with_field(open: usize, tokens: &[Token]) -> bool {
    let mut inside = tokens[open + 1..]
        .iter()
        .filter(|token| !is_trivia(token.kind));
    let named = inside.next().is_some_and(|token| {
        token
            .raw
            .starts_with(|first: char| first == '_' || first.is_alphabetic())
    });
    named
        && inside
            .find(|token| token.raw != "?")
            .is_some_and(|token| matches!(token.raw.as_str(), ":" | "?:"))
}

fn is_record_like_brace(open: usize, tokens: &[Token], angles: &HashSet<usize>) -> bool {
    if member_body_for_open(open, tokens, angles).is_some() {
        return false;
    }
    for token in tokens[..open]
        .iter()
        .rev()
        .filter(|token| !is_trivia(token.kind))
    {
        if matches!(
            token.kind,
            TokenKind::OperatorEquals
                | TokenKind::OperatorArrow
                | TokenKind::PunctuationComma
                | TokenKind::PunctuationBraceLeft
                | TokenKind::PunctuationBraceRight
        ) {
            break;
        }
        if matches!(token.kind, TokenKind::KeywordMatch | TokenKind::KeywordDo) {
            return false;
        }
    }

    let mut previous = tokens[..open]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, token)| !is_trivia(token.kind));
    let Some((_, immediate)) = previous.next() else {
        return false;
    };
    if immediate.kind == TokenKind::IdentifierUpper {
        return true;
    }
    matches!(
        (previous.next().map(|(_, token)| token.kind), immediate.kind),
        (Some(TokenKind::PunctuationDot), TokenKind::IdentifierLower)
    )
}

struct LocalDelimiters {
    matching: Vec<Option<usize>>,
    depths: Vec<usize>,
}

impl LocalDelimiters {
    fn new(indices: &[usize], tokens: &[Token], angles: &HashSet<usize>) -> Self {
        let mut matching = vec![None; indices.len()];
        let mut depths = vec![0; indices.len()];
        let mut stack: Vec<usize> = Vec::new();
        for (position, index) in indices.iter().copied().enumerate() {
            depths[position] = stack.len();
            if angles.contains(&index) {
                continue;
            }
            let kind = tokens[index].kind;
            if is_open_delimiter(kind) {
                stack.push(position);
            } else if is_close_delimiter(kind) {
                let Some(open) = stack.pop() else {
                    continue;
                };
                if delimiters_match(tokens[indices[open]].kind, kind) {
                    matching[open] = Some(position);
                    matching[position] = Some(open);
                }
            }
        }
        Self { matching, depths }
    }

    fn matching_position(&self, position: usize) -> Option<usize> {
        self.matching.get(position).copied().flatten()
    }

    fn depth(&self, position: usize) -> usize {
        self.depths.get(position).copied().unwrap_or_default()
    }

    fn has_direct_comma(
        &self,
        open: usize,
        close: usize,
        indices: &[usize],
        tokens: &[Token],
        angles: &HashSet<usize>,
    ) -> bool {
        let mut angle_depth = 0usize;
        (open + 1..close).any(|position| {
            let index = indices[position];
            if angles.contains(&index) {
                if tokens[index].raw == "<" {
                    angle_depth += 1;
                } else if tokens[index].raw == ">" {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                return false;
            }
            self.depth(position) == self.depth(open) + 1
                && angle_depth == 0
                && tokens
                    .get(index)
                    .is_some_and(|token| token.kind == TokenKind::PunctuationComma)
        })
    }
}

fn has_direct_comma_in_range(
    open: usize,
    close: usize,
    tokens: &[Token],
    matching: &[Option<usize>],
    angles: &HashSet<usize>,
) -> bool {
    let mut cursor = open + 1;
    let mut angle_depth = 0usize;
    let mut previous: Option<usize> = None;
    while cursor < close {
        if is_trivia(tokens[cursor].kind) {
            cursor += 1;
            continue;
        }
        // The commas between a local or member declaration's `where`
        // constraints belong to its header, not to the braces: a block or a
        // member body holding one is still laid out one item per line. A
        // field named `where` follows the brace or a comma instead.
        if angle_depth == 0
            && tokens[cursor].raw == "where"
            && previous.is_some_and(|index| {
                !matches!(
                    tokens[index].kind,
                    TokenKind::PunctuationBraceLeft | TokenKind::PunctuationComma
                )
            })
        {
            cursor += 1;
            while cursor < close
                && !matches!(
                    tokens[cursor].kind,
                    TokenKind::OperatorEquals | TokenKind::PunctuationBraceLeft
                )
            {
                cursor += 1;
            }
            continue;
        }
        previous = Some(cursor);
        if angles.contains(&cursor) {
            if tokens[cursor].raw == "<" {
                angle_depth += 1;
            } else if tokens[cursor].raw == ">" {
                angle_depth = angle_depth.saturating_sub(1);
            }
            cursor += 1;
            continue;
        }
        if angle_depth == 0 && tokens[cursor].kind == TokenKind::PunctuationComma {
            return true;
        }
        if angle_depth == 0 && is_open_delimiter(tokens[cursor].kind) {
            if let Some(nested_close) = matching[cursor] {
                previous = Some(nested_close);
                cursor = nested_close + 1;
                continue;
            }
        }
        cursor += 1;
    }
    false
}

fn is_open_delimiter(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationSquareLeft
            | TokenKind::PunctuationListLeft
    )
}

fn is_close_delimiter(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight
    )
}

fn delimiters_match(open: TokenKind, close: TokenKind) -> bool {
    matches!(
        (open, close),
        (
            TokenKind::PunctuationBraceLeft,
            TokenKind::PunctuationBraceRight
        ) | (
            TokenKind::PunctuationParenLeft,
            TokenKind::PunctuationParenRight
        ) | (
            TokenKind::PunctuationSquareLeft | TokenKind::PunctuationListLeft,
            TokenKind::PunctuationSquareRight
        )
    )
}

fn significant_indices(tokens: &[Token], start: usize, end: usize) -> Vec<usize> {
    (start..end)
        .filter(|index| !is_trivia(tokens[*index].kind))
        .collect()
}

fn is_trivia(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::TriviaSpace | TokenKind::TriviaNewline | TokenKind::Eof
    )
}

/// Whether a token is neither trivia nor a comment.
pub(super) fn is_code(token: &Token) -> bool {
    !is_trivia(token.kind) && token.kind != TokenKind::TriviaComment
}

fn display_width(text: &str) -> usize {
    text.chars().count()
}

/// The extra indent of a line that continues a `let` or `<-` item of a `do`
/// block. Lines inside a delimiter of the item take their indent from it.
fn do_item_continuation(
    item: Option<usize>,
    token_lines: &[usize],
    first: usize,
    tokens: &[Token],
) -> usize {
    let Some(item) = item else {
        return 0;
    };
    let Some(start) = (item..first).find(|index| {
        !is_trivia(tokens[*index].kind) && tokens[*index].kind != TokenKind::TriviaComment
    }) else {
        return 0;
    };
    if token_lines.get(start) == token_lines.get(first) || is_close_delimiter(tokens[first].kind) {
        return 0;
    }
    let mut depth = 0usize;
    let mut binds = tokens[start].kind == TokenKind::KeywordLet
        || tokens[first].kind == TokenKind::OperatorBind;
    for token in &tokens[start..first] {
        if is_open_delimiter(token.kind) {
            depth += 1;
        } else if is_close_delimiter(token.kind) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && token.kind == TokenKind::OperatorBind {
            binds = true;
        }
    }
    usize::from(binds && depth == 0)
}

/// Gives each token the start of the innermost `do` item around it. Looking an
/// item up in the tree for each line would take time with their product.
fn collect_do_items(node: &CstNode, items: &mut [Option<usize>]) {
    if node.kind == "complete-do-item" {
        items[node.start_token..node.end_token].fill(Some(node.start_token));
    }
    for child in &node.children {
        collect_do_items(child, items);
    }
}

#[derive(Clone, Copy)]
struct SourceLine {
    start: usize,
    end: usize,
    indent: usize,
}

fn starts_import(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .filter(|token| is_code(token))
        .find(|token| token.kind != TokenKind::KeywordPub)
        .is_some_and(|token| token.raw == "import")
}

// Read each import as one line before applying the usual width rules.
// Stop at the module path because a declaration also owns trailing trivia.
fn optional_import_breaks(tokens: &[Token], cst: &CstArtifact) -> HashSet<usize> {
    let mut breaks = HashSet::new();
    for decl in &cst.root.children {
        let mut indices =
            (decl.start_token..decl.end_token).filter(|&i| !is_trivia(tokens[i].kind));
        let Some(keyword) = indices.find(|&i| tokens[i].raw != "pub") else {
            continue;
        };
        if tokens[keyword].raw != "import" {
            continue;
        }
        let path = indices.find(|&i| {
            matches!(
                tokens[i].kind,
                TokenKind::LiteralString | TokenKind::TriviaComment
            )
        });
        if let Some(end) = path.filter(|&i| tokens[i].kind == TokenKind::LiteralString) {
            breaks.extend(
                (decl.start_token..end).filter(|&i| tokens[i].kind == TokenKind::TriviaNewline),
            );
        }
    }
    breaks
}

fn source_lines(tokens: &[Token], cst: &CstArtifact) -> Vec<SourceLine> {
    let optional = optional_import_breaks(tokens, cst);
    let eof = tokens
        .iter()
        .position(|token| token.kind == TokenKind::Eof)
        .unwrap_or(tokens.len());
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, token) in tokens.iter().enumerate().take(eof) {
        if token.kind == TokenKind::TriviaNewline && !optional.contains(&index) {
            lines.push(SourceLine {
                start,
                end: index,
                indent: source_indent(&tokens[start..index]),
            });
            start = index + 1;
        }
    }
    if start < eof {
        lines.push(SourceLine {
            start,
            end: eof,
            indent: source_indent(&tokens[start..eof]),
        });
    }
    lines
}

fn source_indent(tokens: &[Token]) -> usize {
    tokens
        .iter()
        .take_while(|token| token.kind == TokenKind::TriviaSpace)
        .map(|token| display_width(&token.raw))
        .sum()
}

fn token_line_map(lines: &[SourceLine], token_count: usize) -> Vec<usize> {
    let mut result = vec![0; token_count];
    for (line_number, line) in lines.iter().enumerate() {
        for token_line in result.iter_mut().take(line.end).skip(line.start) {
            *token_line = line_number;
        }
    }
    result
}

/// Marks the tokens that continue the value of a declaration, outside every
/// delimiter. A line that starts with one is indented by one more level.
fn declaration_continuations(cst: &CstArtifact, tokens: &[Token]) -> Vec<bool> {
    let mut continues = vec![false; tokens.len()];
    for declaration in &cst.root.children {
        // CST declaration ranges include trailing trivia. Standalone comments
        // after the last syntax token belong to the declaration boundary.
        let Some(last_syntax) = (declaration.start_token..declaration.end_token)
            .rev()
            .find(|index| is_code(&tokens[*index]))
        else {
            continue;
        };
        let mut depth = 0usize;
        let mut follows_equals = false;
        for index in declaration.start_token..=last_syntax {
            continues[index] = follows_equals && depth == 0;
            let kind = tokens[index].kind;
            if is_open_delimiter(kind) {
                depth += 1;
            } else if is_close_delimiter(kind) {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && kind == TokenKind::OperatorEquals {
                follows_equals = true;
            }
        }
    }
    continues
}

fn leading_closers(indices: &[usize], tokens: &[Token], angles: &HashSet<usize>) -> usize {
    indices
        .iter()
        .take_while(|index| is_close_delimiter(tokens[**index].kind) && !angles.contains(index))
        .count()
}

#[cfg(test)]
mod tests {
    use seseragi_syntax::{lex, TokenKind};

    use super::{angle_tokens, member_body_for_open, member_body_map, MemberBody};

    #[test]
    fn recognizes_implementation_body_boundaries() {
        let tokens = lex(
            "main.ssrg",
            "impl Score {\n  operator + self -> bonus: Int -> Score = Score { value: bonus }\n}\n",
        );
        let open = tokens
            .tokens
            .iter()
            .position(|token| token.kind == TokenKind::PunctuationBraceLeft)
            .expect("impl body open");
        let close = tokens
            .tokens
            .iter()
            .rposition(|token| token.kind == TokenKind::PunctuationBraceRight)
            .expect("impl body close");

        let angles = angle_tokens(&tokens.tokens);
        assert_eq!(
            member_body_for_open(open, &tokens.tokens, &angles),
            Some(MemberBody::Implementation)
        );
        assert_eq!(
            member_body_map(&tokens.tokens, &angles)[close],
            Some(MemberBody::Implementation)
        );
    }
}

/// Records the levels that each delimiter `indices` leaves open adds to the
/// lines inside it. A group adds none when the block it is around starts on
/// the same line, as in `f (do {`.
fn update_depths(
    depths: &mut Vec<usize>,
    indices: &[usize],
    tokens: &[Token],
    angles: &HashSet<usize>,
    delimiters: &Delimiters,
) {
    let last = *indices.last().expect("non-empty logical line");
    for index in indices.iter().filter(|index| !angles.contains(index)) {
        let kind = tokens[*index].kind;
        if is_open_delimiter(kind) {
            let hugs = *index != last && delimiters.hugs(*index, tokens);
            depths.push(usize::from(!hugs));
        } else if is_close_delimiter(kind) {
            depths.pop();
        }
    }
}

fn push_blank_line(output: &mut Vec<String>) {
    if output.last().is_some_and(|line| !line.is_empty()) {
        output.push(String::new());
    }
}
