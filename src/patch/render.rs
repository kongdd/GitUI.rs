use std::{ops::Range, path::Path};

use super::{Kind, MarkdownLine, Token, lines, markdown, replacement_spans, syntax};

pub const VISIBLE_LINES: usize = 800;
const MAX_BYTES: usize = 256 * 1024;

#[derive(PartialEq, Eq)]
pub struct Patch {
    text: String,
    changed: Vec<Range<usize>>,
    tokens: Vec<[Vec<Token>; 2]>,
    markdown: Option<[Vec<MarkdownLine>; 2]>,
}

impl Patch {
    pub fn new(path: &Path, text: String) -> Self {
        let visible: Vec<_> = lines(&text).take(VISIBLE_LINES).collect();
        let changed = replacement_spans(&visible);
        let can_format = visible.iter().any(|line| line.kind != Kind::Note)
            && visible.iter().map(|line| line.text.len()).sum::<usize>() <= MAX_BYTES;
        let tokens = if can_format { syntax::highlight(path, &visible) } else { Vec::new() };
        let markdown = (can_format && markdown::matches(path))
            .then(|| [true, false].map(|old| markdown::render(&visible, &changed, old)));
        Self { text, changed, tokens, markdown }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn changed(&self, index: usize) -> Range<usize> {
        self.changed[index].clone()
    }

    pub fn tokens(&self, index: usize, old: bool) -> &[Token] {
        self.tokens.get(index).map_or(&[], |pair| &pair[usize::from(!old)])
    }

    pub fn has_markdown_preview(&self) -> bool {
        self.markdown.is_some()
    }

    pub fn markdown(&self, index: usize, old: bool) -> Option<&MarkdownLine> {
        self.markdown.as_ref()?[usize::from(!old)].get(index)
    }
}
