mod preview;
mod render;
mod review;
mod syntax;

pub use preview::{Preview, Previews};
pub use render::{Patch, VISIBLE_LINES};
pub use review::{ReviewChunk, ReviewLocation};
pub use syntax::Token;

use std::ops::Range;

use similar::{ChangeTag, TextDiff};

const MAX_INTRALINE_BYTES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Note,
    Context,
    Added,
    Removed,
}

pub struct Line<'a> {
    pub kind: Kind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: &'a str,
    pub chunk: Option<ReviewChunk>,
    removal_anchor: Option<usize>,
}

pub fn lines(patch: &str) -> impl Iterator<Item = Line<'_>> {
    let mut hunk = None;
    patch.lines().filter_map(move |text| {
        let mut line = Line {
            kind: Kind::Note,
            old: None,
            new: None,
            text,
            chunk: None,
            removal_anchor: None,
        };
        if let Some(chunk) = ReviewChunk::parse(text) {
            hunk = Some((chunk, chunk.starts()));
            line.chunk = Some(chunk);
        } else if let Some((chunk, (old, new))) = &mut hunk {
            match text.as_bytes().first() {
                // Git can omit the context prefix with diff.suppressBlankEmpty.
                Some(b' ') | None => {
                    line.kind = Kind::Context;
                    line.old = Some(advance(old));
                    line.new = Some(advance(new));
                }
                Some(b'+') => {
                    line.kind = Kind::Added;
                    line.new = Some(advance(new));
                }
                Some(b'-') => {
                    line.kind = Kind::Removed;
                    line.old = Some(advance(old));
                    line.removal_anchor = Some(chunk.removal_anchor(*new));
                }
                _ => return Some(line),
            }
            line.chunk = Some(*chunk);
        } else if ["diff --git ", "index ", "--- ", "+++ "]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        {
            return None;
        }
        if line.kind != Kind::Note && !text.is_empty() {
            line.text = &text[1..];
        }
        Some(line)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum SplitRow {
    Note(usize),
    Code(Option<usize>, Option<usize>),
}

pub fn split_rows(lines: &[Line<'_>]) -> Vec<SplitRow> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        match line.kind {
            Kind::Note => rows.push(SplitRow::Note(index)),
            Kind::Context => rows.push(SplitRow::Code(Some(index), Some(index))),
            Kind::Added | Kind::Removed => {
                let (deleted, inserted) = change_run(&lines[index..]);
                rows.extend((0..deleted.max(inserted)).map(|offset| {
                    SplitRow::Code(
                        (offset < deleted).then_some(index + offset),
                        (offset < inserted).then_some(index + deleted + offset),
                    )
                }));
                index += deleted + inserted;
                continue;
            }
        }
        index += 1;
    }
    rows
}

pub fn replacement_spans(lines: &[Line<'_>]) -> Vec<Vec<Range<usize>>> {
    let mut spans = vec![Vec::new(); lines.len()];
    let mut index = 0;
    while index < lines.len() {
        let (deleted, inserted) = change_run(&lines[index..]);
        if deleted == inserted {
            for old in index..index + deleted {
                let new = old + deleted;
                (spans[old], spans[new]) = changed_spans(lines[old].text, lines[new].text, true);
            }
        }
        index += (deleted + inserted).max(1);
    }
    spans
}

fn change_run(lines: &[Line<'_>]) -> (usize, usize) {
    let deleted = run_len(lines, Kind::Removed);
    (deleted, run_len(&lines[deleted..], Kind::Added))
}

fn run_len(lines: &[Line<'_>], kind: Kind) -> usize {
    lines.iter().take_while(|line| line.kind == kind).count()
}

pub fn path_change_spans(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    changed_spans(old, new, false)
}

fn changed_spans(
    old: &str,
    new: &str,
    require_shared_edge: bool,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let prefix = matching_bytes(old.chars(), new.chars());
    let suffix = matching_bytes(old[prefix..].chars().rev(), new[prefix..].chars().rev());
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    if require_shared_edge && prefix + suffix == 0 {
        return (removed, added);
    }
    let (old, new) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    if old.len() + new.len() > MAX_INTRALINE_BYTES {
        append_span(&mut removed, prefix..prefix + old.len());
        append_span(&mut added, prefix..prefix + new.len());
        return (removed, added);
    }
    let (mut left, mut right) = (prefix, prefix);
    for change in TextDiff::from_chars(old, new).iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            ChangeTag::Equal => {
                left += len;
                right += len;
            }
            ChangeTag::Delete => {
                append_span(&mut removed, left..left + len);
                left += len;
            }
            ChangeTag::Insert => {
                append_span(&mut added, right..right + len);
                right += len;
            }
        }
    }
    (removed, added)
}

fn append_span(spans: &mut Vec<Range<usize>>, span: Range<usize>) {
    if span.is_empty() {
        return;
    }
    match spans.last_mut() {
        Some(last) if last.end == span.start => last.end = span.end,
        _ => spans.push(span),
    }
}

fn matching_bytes(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
    a.zip(b).take_while(|(a, b)| a == b).map(|(ch, _)| ch.len_utf8()).sum()
}

fn advance(line: &mut usize) -> usize {
    let number = *line;
    *line = number.saturating_add(1);
    number
}
