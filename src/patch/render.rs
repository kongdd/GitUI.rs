use std::{ops::Range, path::Path, sync::Arc};

use super::{Kind, Token, lines, replacement_spans, syntax};

pub const VISIBLE_LINES: usize = 800;
const MAX_BYTES: usize = 256 * 1024;

#[derive(PartialEq, Eq)]
pub struct Patch {
    text: Arc<str>,
    lossy: bool,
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
        Self { text: text.into(), lossy: false, changed, tokens }
    }

    pub fn from_bytes(path: &Path, bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Self::new(path, text),
            Err(error) => Self {
                lossy: true,
                ..Self::new(path, String::from_utf8_lossy(error.as_bytes()).into_owned())
            },
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Only a lossless preview can serve as the snapshot for a hunk edit.
    pub fn snapshot(&self) -> Option<&Arc<str>> {
        (!self.lossy).then_some(&self.text)
    }

    pub fn changed(&self, index: usize) -> &[Range<usize>] {
        &self.changed[index]
    }

    pub fn tokens(&self, index: usize, old: bool) -> &[Token] {
        self.tokens.get(index).map_or(&[], |pair| &pair[usize::from(!old)])
    }
}
