use std::{ops::Range, path::Path};

use super::{Kind, Token, lines, replacement_spans, syntax};

pub const VISIBLE_LINES: usize = 800;
const MAX_BYTES: usize = 256 * 1024;

#[derive(PartialEq, Eq)]
pub struct Patch {
    text: String,
    changed: Vec<Vec<Range<usize>>>,
    tokens: Vec<[Vec<Token>; 2]>,
}

impl Patch {
    pub fn new(path: &Path, text: String) -> Self {
        let visible: Vec<_> = lines(&text).take(VISIBLE_LINES).collect();
        let changed = replacement_spans(&visible);
        let can_format = visible.iter().any(|line| line.kind != Kind::Note)
            && visible.iter().map(|line| line.text.len()).sum::<usize>() <= MAX_BYTES;
        let tokens = if can_format { syntax::highlight(path, &visible) } else { Vec::new() };
        Self { text, changed, tokens }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn changed(&self, index: usize) -> &[Range<usize>] {
        &self.changed[index]
    }

    pub fn tokens(&self, index: usize, old: bool) -> &[Token] {
        self.tokens.get(index).map_or(&[], |pair| &pair[usize::from(!old)])
    }
}
