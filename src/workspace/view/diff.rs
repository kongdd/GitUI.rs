#[cfg(test)]
#[path = "../../../tests/workspace/diff_layout.rs"]
mod tests;

use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line, Patch, SplitRow, Token, VISIBLE_LINES};
use gpui::{
    Div, FontStyle, FontWeight, HighlightStyle, IntoElement, StyledText, UnderlineStyle,
    combine_highlights, div, prelude::*, px, rgb,
};

use super::{BORDER, PAPER, column, notice, row};

const LINE_HEIGHT: f32 = 15.;
const GUTTER_WIDTH: f32 = 28.;
const GUTTER: u32 = 0xf1f3f4;

pub(super) fn view(patch: &Patch, split: bool) -> impl IntoElement {
    let mut lines = patch::lines(patch.text());
    let visible: Vec<_> = lines.by_ref().take(VISIBLE_LINES).collect();
    let body = if split {
        split_view(patch, &visible)
    } else {
        column().min_w_0().whitespace_normal().children(visible.iter().enumerate().map(
            |(index, line)| {
                code_row(line, patch, index, line.kind == Kind::Removed, line.new, true)
            },
        ))
    };
    column()
        .min_w_0()
        .font_family("Menlo")
        .text_size(px(11.))
        .line_height(px(LINE_HEIGHT))
        .text_color(rgb(0x303030))
        .child(body)
        .when(lines.next().is_some(), |body| body.child(notice("Preview truncated")))
}

fn split_view(patch: &Patch, lines: &[Line<'_>]) -> Div {
    let rows = patch::split_rows(lines);
    row().items_start().gap_x(px(1.)).bg(rgb(BORDER)).whitespace_nowrap().children(
        [("patch-old", true), ("patch-new", false)].map(|(id, old)| {
            let cells = rows.iter().map(|row| match *row {
                SplitRow::Note(index) => hunk(if old { lines[index].text } else { "" }),
                SplitRow::Code(left, right) => {
                    let Some(index) = (if old { left } else { right }) else {
                        return div().h(px(LINE_HEIGHT)).bg(rgb(GUTTER));
                    };
                    let line = &lines[index];
                    let number = if old { line.old } else { line.new };
                    code_row(line, patch, index, old, number, false)
                }
            });
            column()
                .id(id)
                .overflow_x_scroll()
                .flex_1()
                .min_w_0()
                .child(column().min_w_full().flex_shrink_0().children(cells))
        }),
    )
}

fn code_row(
    line: &Line<'_>,
    patch: &Patch,
    index: usize,
    old: bool,
    number: Option<usize>,
    wrap: bool,
) -> Div {
    let changed = patch.changed(index);
    let (background, highlight) = match line.kind {
        Kind::Added if changed.is_empty() => (0xb8efbd, 0xb8efbd),
        Kind::Added => (0xdff8e3, 0xb7e9bd),
        Kind::Removed => (0xfce1e0, 0xf4c1bf),
        Kind::Context => (PAPER, PAPER),
        Kind::Note => return hunk(line.text),
    };
    let tokens = patch.tokens(index, old);
    row()
        .items_start()
        .min_h(px(LINE_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(background))
        .child(gutter(number))
        .child(div().when(wrap, |text| text.flex_1().min_w_0()).child(code(
            line.text,
            tokens,
            changed,
            highlight,
            line.kind == Kind::Context,
        )))
}

fn gutter(number: Option<usize>) -> Div {
    div()
        .w(px(GUTTER_WIDTH))
        .self_stretch()
        .pr_2()
        .flex_shrink_0()
        .bg(rgb(GUTTER))
        .text_right()
        .text_color(rgb(0x909599))
        .child(number.map(|n| n.to_string()).unwrap_or_default())
}

fn code(
    text: &str,
    tokens: &[Token],
    spans: &[Range<usize>],
    highlight: u32,
    context: bool,
) -> StyledText {
    let colors = tokens.iter().map(|token| {
        let style = HighlightStyle {
            font_style: token.italic.then_some(FontStyle::Italic),
            font_weight: token.bold.then_some(FontWeight::BOLD),
            underline: token
                .underline
                .then_some(UnderlineStyle { thickness: px(1.), ..Default::default() }),
            background_color: token.background.filter(|_| context).map(|color| rgb(color).into()),
            ..rgb(token.color).into()
        };
        (token.range.clone(), style)
    });
    let styled = StyledText::new(text.replace('\t', "    "));
    if spans.is_empty() {
        return styled.with_highlights(expand_tabs(text, colors));
    }
    let changed =
        HighlightStyle { background_color: Some(rgb(highlight).into()), ..Default::default() };
    let spans = spans.iter().cloned().map(|span| (span, changed));
    styled.with_highlights(expand_tabs(text, combine_highlights(colors, spans)))
}

fn expand_tabs<'a>(
    text: &'a str,
    highlights: impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a,
) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a {
    let (mut last, mut extra) = (0, 0);
    let mut offset = move |end| {
        extra += 3 * text[last..end].bytes().filter(|byte| *byte == b'\t').count();
        last = end;
        end + extra
    };
    highlights.map(move |(range, style)| (offset(range.start)..offset(range.end), style))
}

fn hunk(text: &str) -> Div {
    row()
        .h(px(28.))
        .flex_shrink_0()
        .pl(px(GUTTER_WIDTH))
        .bg(rgb(0xe0ebf5))
        .text_color(rgb(0x54616b))
        .child(if text.starts_with("@@ ") { String::new() } else { text.to_owned() })
}
