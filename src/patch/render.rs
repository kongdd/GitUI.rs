use std::{ops::Range, path::Path, sync::Arc};

use super::{Kind, Line, Token, lines, replacement_spans, syntax};

pub const VISIBLE_LINES: usize = 800;
const MAX_BYTES: usize = 256 * 1024;

#[derive(PartialEq, Eq)]
pub struct Patch {
    text: Arc<str>,
    lossy: bool,
    hide_binary_notice: bool,
    changed: Vec<Vec<Range<usize>>>,
    tokens: Vec<[Vec<Token>; 2]>,
}

impl Patch {
    pub fn new(path: &Path, text: String) -> Self {
        Self::build(path, text, false, false)
    }

    pub fn from_bytes(path: &Path, bytes: Vec<u8>) -> Self {
        Self::decode(path, bytes, false)
    }

    pub fn for_image(path: &Path, bytes: Vec<u8>) -> Self {
        Self::decode(path, bytes, true)
    }

    fn decode(path: &Path, bytes: Vec<u8>, hide_binary_notice: bool) -> Self {
        let (text, lossy) = match String::from_utf8(bytes) {
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).into_owned(), true),
        };
        Self::build(path, text, lossy, hide_binary_notice)
    }

    fn build(path: &Path, text: String, lossy: bool, hide_binary_notice: bool) -> Self {
        let visible: Vec<_> =
            display_lines(&text, hide_binary_notice).take(VISIBLE_LINES).collect();
        let changed = replacement_spans(&visible);
        let can_format = visible.iter().any(|line| line.kind != Kind::Note)
            && visible.iter().map(|line| line.text.len()).sum::<usize>() <= MAX_BYTES;
        let tokens = if can_format { syntax::highlight(path, &visible) } else { Vec::new() };
        Self { text: text.into(), lossy, hide_binary_notice, changed, tokens }
    }

    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        display_lines(&self.text, self.hide_binary_notice)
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

fn display_lines(text: &str, hide_binary_notice: bool) -> impl Iterator<Item = Line<'_>> {
    lines(text).filter(move |line| {
        !(hide_binary_notice
            && line.kind == Kind::Note
            && line.text.starts_with("Binary files ")
            && line.text.ends_with(" differ"))
    })
}
