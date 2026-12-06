use std::{ops::Range, path::Path, sync::LazyLock};

use syntect::{
    easy::HighlightLines,
    highlighting::{Color, FontStyle, StyleModifier, Theme, ThemeItem},
    parsing::{Scope, SyntaxReference, SyntaxSet},
};
use two_face::theme::EmbeddedThemeName;

use super::Line;

const MAX_LINE_BYTES: usize = 8 * 1024;
const MARKDOWN_INK: u32 = 0x303030;
const CODE_BACKGROUND: u32 = 0xe9ecef;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_no_newlines);
static THEME: LazyLock<Theme> =
    LazyLock::new(|| two_face::theme::extra()[EmbeddedThemeName::ColdarkCold].clone());
static MARKDOWN_THEME: LazyLock<Theme> = LazyLock::new(markdown_theme);
static MARKDOWN_SCOPE: LazyLock<Scope> =
    LazyLock::new(|| Scope::new("text.html.markdown").unwrap());

#[derive(Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub color: u32,
    pub background: Option<u32>,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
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

fn markdown_theme() -> Theme {
    let mut theme = THEME.clone();
    theme.settings.foreground = Some(color(MARKDOWN_INK));
    let rules = [
        ("entity.name.section.markdown, markup.bold.markdown", MARKDOWN_INK, FontStyle::BOLD, None),
        ("markup.italic.markdown", MARKDOWN_INK, FontStyle::ITALIC, None),
        (
            "punctuation.definition.bold, punctuation.definition.italic",
            0xb56bab,
            FontStyle::empty(),
            None,
        ),
        ("punctuation.definition.heading", 0xe04a59, FontStyle::BOLD, None),
        (
            "markup.underline.link.markdown, markup.underline.link.image.markdown",
            0x277fc1,
            FontStyle::UNDERLINE,
            None,
        ),
        (
            "meta.link.inline.description.markdown, meta.image.inline.description.markdown",
            MARKDOWN_INK,
            FontStyle::empty(),
            None,
        ),
        (
            "punctuation.definition.link, punctuation.definition.image, punctuation.definition.metadata",
            0x20989b,
            FontStyle::empty(),
            None,
        ),
        ("markup.raw.inline.markdown", MARKDOWN_INK, FontStyle::empty(), Some(CODE_BACKGROUND)),
        (
            "punctuation.definition.raw.begin.markdown, punctuation.definition.raw.end.markdown",
            0x20989b,
            FontStyle::empty(),
            None,
        ),
    ];
    theme.scopes.splice(
        ..0,
        rules.map(|(scope, ink, font, background)| ThemeItem {
            scope: scope.parse().unwrap(),
            style: StyleModifier {
                foreground: Some(color(ink)),
                font_style: Some(font),
                background: background.map(color),
            },
        }),
    );
    theme
}

fn color(rgb: u32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color { r, g, b, a: 255 }
}

fn highlighter(syntax: &SyntaxReference) -> impl FnMut(&str, Option<usize>) -> Vec<Token> {
    let markdown = syntax.scope == *MARKDOWN_SCOPE;
    let theme = if markdown { &*MARKDOWN_THEME } else { &*THEME };
    let mut state = None;
    move |text, number| {
        let Some(number) = number.filter(|_| text.len() <= MAX_LINE_BYTES) else {
            return Vec::new();
        };
        // Diff hunks omit lines, so resume parsing only when this side is contiguous.
        let mut parser = state
            .take()
            .filter(|(next, _)| *next == number)
            .map_or_else(|| HighlightLines::new(syntax, theme), |(_, parser)| parser);
        let Ok(parts) = parser.highlight_line(text, &SYNTAXES) else { return Vec::new() };
        state = Some((number + 1, parser));
        parts
            .into_iter()
            .filter(|(_, part)| !part.is_empty())
            .scan(0, |start, (style, part)| {
                let end = *start + part.len();
                let Color { r, g, b, .. } = style.foreground;
                let font = style.font_style;
                let token = Token {
                    range: *start..end,
                    color: u32::from_be_bytes([0, r, g, b]),
                    background: (markdown && style.background == color(CODE_BACKGROUND))
                        .then_some(CODE_BACKGROUND),
                    italic: font.contains(FontStyle::ITALIC),
                    bold: font.contains(FontStyle::BOLD),
                    underline: font.contains(FontStyle::UNDERLINE),
                };
                *start = end;
                Some(token)
            })
            .collect()
    }
}
