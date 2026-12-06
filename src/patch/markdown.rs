use std::{ops::Range, path::Path};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::Line;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkdownStyle {
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub quote: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownLine {
    pub text: String,
    pub runs: Vec<(Range<usize>, MarkdownStyle)>,
    pub changed: Range<usize>,
}

pub(super) fn matches(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
        ["md", "markdown", "mdown", "mkd"].iter().any(|name| ext.eq_ignore_ascii_case(name))
    })
}

pub(super) fn render(lines: &[Line<'_>], changed: &[Range<usize>], old: bool) -> Vec<MarkdownLine> {
    let mut output = vec![MarkdownLine::default(); lines.len()];
    let side: Vec<_> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let number = if old { line.old } else { line.new }?;
            Some((number, index, line.text))
        })
        .collect();
    // A gap in the diff does not carry open Markdown blocks to the next hunk.
    for chunk in side.chunk_by(|a, b| a.0 + 1 == b.0) {
        let mut source = String::new();
        let starts: Vec<_> = chunk
            .iter()
            .map(|&(_, index, text)| {
                let start = source.len();
                source.push_str(text);
                source.push('\n');
                (start, index)
            })
            .collect();
        Document { source: &source, starts: &starts, changed, output: &mut output }.render();
    }
    output
}

struct Document<'a> {
    source: &'a str,
    starts: &'a [(usize, usize)],
    changed: &'a [Range<usize>],
    output: &'a mut [MarkdownLine],
}

impl Document<'_> {
    fn render(mut self) {
        let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut styles = vec![MarkdownStyle::default()];
        let mut lists = Vec::new();
        for (event, range) in Parser::new_ext(self.source, options).into_offset_iter() {
            let mut style = *styles.last().unwrap();
            match event {
                Event::Start(tag) => {
                    match tag {
                        Tag::Heading { level, .. } => style.heading = level as u8,
                        Tag::Strong => style.bold = true,
                        Tag::Emphasis => style.italic = true,
                        Tag::Strikethrough => style.strike = true,
                        Tag::Link { .. } => style.link = true,
                        Tag::CodeBlock(_) => style.code = true,
                        Tag::BlockQuote(_) => style.quote = true,
                        Tag::List(start) => lists.push(start),
                        Tag::Item => self.list_marker(range.start, &mut lists, style),
                        _ => {}
                    }
                    styles.push(style);
                }
                Event::End(tag) => {
                    styles.pop();
                    if matches!(tag, TagEnd::List(_)) {
                        lists.pop();
                    }
                }
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                    self.emit(&text, range, style);
                }
                Event::Code(text) => {
                    style.code = true;
                    self.inline_code(&text, range, style);
                }
                Event::Rule => self.emit("────────", range, style),
                Event::TaskListMarker(checked) => {
                    self.emit(if checked { "☑ " } else { "☐ " }, range, style);
                }
                _ => {}
            }
        }
    }

    fn list_marker(&mut self, start: usize, lists: &mut [Option<u64>], style: MarkdownStyle) {
        let Some((item, parents)) = lists.split_last_mut() else { return };
        let label = match item {
            Some(number) => {
                let label = format!("{number}. ");
                *number = number.saturating_add(1);
                label
            }
            None => "• ".into(),
        };
        let raw = &self.source[start..];
        let marker = raw.trim_start_matches([' ', '\t']);
        let start = start + raw.len() - marker.len();
        let end = start + marker.find(char::is_whitespace).unwrap_or(marker.len());
        let indent = "  ".repeat(parents.len().min(8));
        self.emit(&format!("{indent}{label}"), start..end, style);
    }

    fn inline_code(&mut self, text: &str, range: Range<usize>, style: MarkdownStyle) {
        let fence = self.source[range.clone()].bytes().take_while(|&byte| byte == b'`').count();
        let content = range.start + fence..range.end - fence;
        let raw = &self.source[content.clone()];
        // Keep multiline spans on their original diff rows, rather than joining the lines.
        self.emit(if raw.contains('\n') { raw } else { text }, content, style);
    }

    fn emit(&mut self, text: &str, range: Range<usize>, style: MarkdownStyle) {
        let mut start = range.start;
        let source = &self.source[range];
        for (text, raw) in text.split_terminator('\n').zip(source.split_inclusive('\n')) {
            let raw_text = raw.trim_end_matches('\n');
            let exact = raw_text.find(text);
            let (offset, len) = exact.map_or((0, raw_text.len()), |at| (at, text.len()));
            self.push(text, start + offset..start + offset + len, style, exact.is_some());
            start += raw.len();
        }
    }

    fn push(&mut self, text: &str, range: Range<usize>, style: MarkdownStyle, exact: bool) {
        if text.is_empty() {
            return;
        }
        let (start, index) =
            self.starts[self.starts.partition_point(|&(start, _)| start <= range.start) - 1];
        let row = &mut self.output[index];
        if style.quote && row.text.is_empty() {
            row.text.push_str("│ ");
        }
        let offset = row.text.len();
        row.text.push_str(text);
        let end = row.text.len();
        if style != MarkdownStyle::default() {
            row.runs.push((offset..end, style));
        }
        let changed = &self.changed[index];
        let from = (range.start - start).max(changed.start);
        let to = (range.end - start).min(changed.end);
        if from < to {
            let projected = if exact {
                let relative = range.start - start;
                offset + (from - relative)..offset + (to - relative)
            } else {
                offset..end
            };
            if row.changed.is_empty() {
                row.changed = projected;
            } else {
                row.changed.end = projected.end;
            }
        }
    }
}
