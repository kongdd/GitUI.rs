use std::{ops::Range, path::Path, sync::Arc};

use super::{Kind, Line, Token, lines, replacement_spans, syntax};

pub const VISIBLE_LINES: usize = 800;
const MAX_BYTES: usize = 256 * 1024;
const BINARY_CHANGED: &str = "<binary file changed>";

#[derive(PartialEq, Eq)]
pub struct Patch {
    text: Arc<str>,
    lossy: bool,
    binary_notice: Option<String>,
    changed: Vec<Vec<Range<usize>>>,
    tokens: Vec<[Vec<Token>; 2]>,
}

impl Patch {
    pub fn new(path: &Path, text: String) -> Self {
        Self::build(path, text, false, Some(BINARY_CHANGED.into()))
    }

    pub fn from_bytes(path: &Path, bytes: Vec<u8>) -> Self {
        Self::decode(path, bytes, Some(BINARY_CHANGED.into()))
    }

    pub fn for_image(path: &Path, bytes: Vec<u8>) -> Self {
        Self::decode(path, bytes, None)
    }

    pub(crate) fn has_binary_notice(&self) -> bool {
        binary_section(&self.text).is_some()
    }

    pub(crate) fn from_diffstat(path: &Path, mut bytes: Vec<u8>) -> Self {
        // --patch-with-stat separates its stat table from the original patch with a blank line.
        let Some(end) = bytes.windows(2).position(|pair| pair == b"\n\n") else {
            return Self::from_bytes(path, bytes);
        };
        let sizes = String::from_utf8_lossy(&bytes[..end]).lines().find_map(binary_sizes);
        bytes.drain(..end + 2);
        let mut patch = Self::from_bytes(path, bytes);
        if let Some((old, new)) = sizes
            && let Some(section) = binary_section(&patch.text)
        {
            // Git combines a type change in diffstat, but emits separate delete and add patches.
            let header = section.lines().nth(1).unwrap_or_default();
            let old = if header.starts_with("new file mode ") { 0 } else { old };
            let new = if header.starts_with("deleted file mode ") { 0 } else { new };
            patch.binary_notice = Some(binary_summary(old, new));
        }
        patch
    }

    fn decode(path: &Path, bytes: Vec<u8>, binary_notice: Option<String>) -> Self {
        let (text, lossy) = match String::from_utf8(bytes) {
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).into_owned(), true),
        };
        Self::build(path, text, lossy, binary_notice)
    }

    fn build(path: &Path, text: String, lossy: bool, binary_notice: Option<String>) -> Self {
        let visible: Vec<_> =
            display_lines(&text, binary_notice.as_deref()).take(VISIBLE_LINES).collect();
        let changed = replacement_spans(&visible);
        let can_format = visible.iter().any(|line| line.kind != Kind::Note)
            && visible.iter().map(|line| line.text.len()).sum::<usize>() <= MAX_BYTES;
        let tokens = if can_format { syntax::highlight(path, &visible) } else { Vec::new() };
        Self { text: text.into(), lossy, binary_notice, changed, tokens }
    }

    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        display_lines(&self.text, self.binary_notice.as_deref())
    }

    pub fn is_binary_summary(&self, line: &Line<'_>) -> bool {
        line.kind == Kind::Note && self.binary_notice.as_deref() == Some(line.text)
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

fn display_lines<'a>(text: &'a str, notice: Option<&'a str>) -> impl Iterator<Item = Line<'a>> {
    lines(text).filter_map(move |mut line| {
        if line.kind == Kind::Note && is_binary_notice(line.text) {
            line.text = notice?;
        }
        Some(line)
    })
}

fn is_binary_notice(line: &str) -> bool {
    line.starts_with("Binary files ") && line.ends_with(" differ")
}

fn binary_section(text: &str) -> Option<&str> {
    text.split("\ndiff --git ").find(|section| {
        section.lines().take_while(|line| !line.starts_with("@@ ")).any(is_binary_notice)
    })
}

fn binary_sizes(stat: &str) -> Option<(u64, u64)> {
    let (_, sizes) = stat.rsplit_once(" | Bin ")?;
    let (old, new) = sizes.strip_suffix(" bytes")?.split_once(" -> ")?;
    Some((old.parse().ok()?, new.parse().ok()?))
}

fn binary_summary(old: u64, new: u64) -> String {
    let sign = if new < old { '-' } else { '+' };
    format!("<binary file changed: {} ({sign}{})>", byte_size(new), byte_size(new.abs_diff(old)))
}

fn byte_size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if size < 1024. {
            return if unit == "B" { format!("{bytes} B") } else { format!("{size:.2} {unit}") };
        }
        size /= 1024.;
    }
    unreachable!()
}
