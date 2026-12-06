use std::{ops::Range, path::Path, sync::LazyLock};

use syntect::{
    easy::HighlightLines,
    highlighting::{FontStyle, Theme},
    parsing::{SyntaxReference, SyntaxSet},
};
use two_face::theme::EmbeddedThemeName;

use super::Line;
const MAX_LINE_BYTES: usize = 8 * 1024;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_no_newlines);
static THEME: LazyLock<Theme> =
    LazyLock::new(|| two_face::theme::extra()[EmbeddedThemeName::ColdarkCold].clone());

#[derive(Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub color: u32,
    pub italic: bool,
}

pub(super) fn highlight(path: &Path, lines: &[Line<'_>]) -> Vec<[Vec<Token>; 2]> {
    let Some(syntax) = syntax(path, lines) else { return Vec::new() };
    let [mut old, mut new] = [highlighter(syntax), highlighter(syntax)];
    lines.iter().map(|line| [old(line.text, line.old), new(line.text, line.new)]).collect()
}

fn syntax(path: &Path, lines: &[Line<'_>]) -> Option<&'static SyntaxReference> {
    let by_name =
        |name: Option<&std::ffi::OsStr>| SYNTAXES.find_syntax_by_extension(name?.to_str()?);
    by_name(path.file_name()).or_else(|| by_name(path.extension())).or_else(|| {
        let first = lines.iter().find(|line| line.new == Some(1));
        let line = first
            .or_else(|| lines.iter().find(|line| line.old == Some(1)))
            .filter(|line| line.text.len() <= MAX_LINE_BYTES)?;
        SYNTAXES.find_syntax_by_first_line(line.text)
    })
}

fn highlighter(syntax: &SyntaxReference) -> impl FnMut(&str, Option<usize>) -> Vec<Token> {
    let mut state = None;
    move |text, number| {
        let Some(number) = number.filter(|_| text.len() <= MAX_LINE_BYTES) else {
            return Vec::new();
        };
        // Diff hunks omit lines, so resume parsing only when this side is contiguous.
        let mut parser = state
            .take()
            .filter(|(next, _)| *next == number)
            .map_or_else(|| HighlightLines::new(syntax, &THEME), |(_, parser)| parser);
        let Ok(parts) = parser.highlight_line(text, &SYNTAXES) else { return Vec::new() };
        state = Some((number + 1, parser));
        parts
            .into_iter()
            .filter(|(_, part)| !part.is_empty())
            .scan(0, |start, (style, part)| {
                let end = *start + part.len();
                let rgb = style.foreground;
                let color = u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]);
                let italic = style.font_style.contains(FontStyle::ITALIC);
                let token = Token { range: *start..end, color, italic };
                *start = end;
                Some(token)
            })
            .collect()
    }
}
