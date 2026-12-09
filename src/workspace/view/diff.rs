#[cfg(test)]
#[path = "../../../tests/workspace/diff_layout.rs"]
mod tests;

use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line, Patch, SplitRow, Token, VISIBLE_LINES};
use gpui::{
    Div, FontStyle, FontWeight, HighlightStyle, Pixels, Stateful, StyledText, UnderlineStyle,
    combine_highlights, div, prelude::*, px, rgb,
};

use super::{BORDER, PAPER, column, notice, row};

const LINE_HEIGHT: f32 = 15.;
const HUNK_HEIGHT: f32 = 29.;
const GUTTER_PADDING: f32 = 8.;
const DIGIT_WIDTH: f32 = 7.; // Rounded up for 11 px Menlo.
const GUTTER: u32 = 0xf1f3f4;

type Controls<'a> = &'a dyn Fn(usize, &str) -> Stateful<Div>;

struct HunkControls<'a> {
    render: Option<Controls<'a>>,
    cutoff: usize,
}

impl<'a> HunkControls<'a> {
    fn at(&self, index: usize, line: &Line<'_>) -> Option<Controls<'a>> {
        self.render.filter(|_| index < self.cutoff && is_hunk_header(line))
    }
}

pub(super) fn view(
    patch: &Patch,
    split: bool,
    pending: Option<&str>,
    render: Option<Controls<'_>>,
) -> Div {
    let mut lines = patch::lines(patch.text());
    let visible: Vec<_> = lines.by_ref().take(VISIBLE_LINES).collect();
    let omitted = lines.next();
    // A truncated hunk may contain edits that the user cannot see.
    let cutoff = if omitted.as_ref().is_some_and(|line| !is_hunk_header(line)) {
        visible.iter().rposition(is_hunk_header).unwrap_or(visible.len())
    } else {
        visible.len()
    };
    let controls = HunkControls { render, cutoff };
    let hidden = pending.and_then(|header| hidden_hunk(&visible, header)).unwrap_or_default();
    let gutter_width = gutter_width(&visible, split);
    let body = if split {
        split_view(patch, &visible, gutter_width, controls, &hidden)
    } else {
        let rows = visible.iter().enumerate().filter(|(index, _)| !hidden.contains(index));
        column().min_w_0().whitespace_normal().children(rows.map(|(index, line)| {
            if let Some(render) = controls.at(index, line) {
                return note(gutter_width, HUNK_HEIGHT)
                    .child(div().flex_1().min_w_0().text_ellipsis().child(line.text.to_owned()))
                    .child(render(index, line.text));
            }
            code_row(line, patch, index, line.kind == Kind::Removed, line.new, true, gutter_width)
        }))
    };
    column()
        .min_w_0()
        .font_family("Menlo")
        .text_size(px(11.))
        .line_height(px(LINE_HEIGHT))
        .text_color(rgb(0x303030))
        .child(body)
        .when(omitted.is_some(), |body| body.child(notice("Preview truncated")))
}

// Keep source indices intact so the remaining rows can reuse their syntax highlights.
fn hidden_hunk(lines: &[Line<'_>], header: &str) -> Option<Range<usize>> {
    let start = lines.iter().position(|line| is_hunk_header(line) && line.text == header)?;
    let end = lines[start + 1..]
        .iter()
        .position(is_hunk_header)
        .map_or(lines.len(), |offset| start + 1 + offset);
    Some(start..end)
}

fn gutter_width(lines: &[Line<'_>], split: bool) -> Pixels {
    let max = lines
        .iter()
        .filter_map(|line| if split { line.old.max(line.new) } else { line.new })
        .max()
        .unwrap_or(0);
    let digits = (max.checked_ilog10().unwrap_or(0) + 1).max(2);
    px(2. * GUTTER_PADDING + digits as f32 * DIGIT_WIDTH)
}

fn split_view(
    patch: &Patch,
    lines: &[Line<'_>],
    gutter_width: Pixels,
    controls: HunkControls<'_>,
    hidden: &Range<usize>,
) -> Div {
    let mut actions = Vec::new();
    let mut top = 0.;
    let rows: Vec<_> = patch::split_rows(lines)
        .into_iter()
        .filter(|row| match *row {
            SplitRow::Note(index) => !hidden.contains(&index),
            SplitRow::Code(left, right) => {
                left.or(right).is_some_and(|index| !hidden.contains(&index))
            }
        })
        .map(|row| {
            let height = if let SplitRow::Note(index) = row
                && let Some(render) = controls.at(index, &lines[index])
            {
                // Keep the buttons fixed while either column scrolls horizontally.
                let buttons = render(index, lines[index].text);
                actions.push(buttons.absolute().top(px(top)).right_0().h(px(HUNK_HEIGHT)));
                HUNK_HEIGHT
            } else {
                LINE_HEIGHT
            };
            top += height;
            (row, height)
        })
        .collect();
    row()
        .relative()
        .items_start()
        .gap_x(px(1.))
        .bg(rgb(BORDER))
        .whitespace_nowrap()
        .children([("patch-old", true), ("patch-new", false)].map(|(id, old)| {
            let cells = rows.iter().map(|(row, height)| match *row {
                SplitRow::Note(index) => note(gutter_width, *height)
                    .when(old, |note| note.child(lines[index].text.to_owned())),
                SplitRow::Code(left, right) => {
                    let Some(index) = (if old { left } else { right }) else {
                        return div().h(px(*height)).bg(rgb(GUTTER));
                    };
                    let line = &lines[index];
                    let number = if old { line.old } else { line.new };
                    code_row(line, patch, index, old, number, false, gutter_width)
                }
            });
            column()
                .id(id)
                .overflow_x_scroll()
                .flex_1()
                .min_w_0()
                .child(column().min_w_full().flex_shrink_0().children(cells))
        }))
        .children(actions)
}

fn is_hunk_header(line: &Line<'_>) -> bool {
    line.kind == Kind::Note && line.text.starts_with("@@ ")
}

fn code_row(
    line: &Line<'_>,
    patch: &Patch,
    index: usize,
    old: bool,
    number: Option<usize>,
    wrap: bool,
    gutter_width: Pixels,
) -> Div {
    let changed = patch.changed(index);
    let (background, highlight) = match line.kind {
        Kind::Added if changed.is_empty() => (0xb8efbd, 0xb8efbd),
        Kind::Added => (0xdff8e3, 0xb7e9bd),
        Kind::Removed => (0xfce1e0, 0xf4c1bf),
        Kind::Context => (PAPER, PAPER),
        Kind::Note => return note(gutter_width, LINE_HEIGHT).child(line.text.to_owned()),
    };
    let tokens = patch.tokens(index, old);
    row()
        .items_start()
        .min_h(px(LINE_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(background))
        .child(gutter(number, gutter_width))
        .child(div().when(wrap, |text| text.flex_1().min_w_0()).child(code(
            line.text,
            tokens,
            changed,
            highlight,
            line.kind == Kind::Context,
        )))
}

fn gutter(number: Option<usize>, width: Pixels) -> Div {
    div()
        .w(width)
        .self_stretch()
        .px(px(GUTTER_PADDING))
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

fn note(gutter_width: Pixels, height: f32) -> Div {
    row()
        .h(px(height))
        .flex_shrink_0()
        .whitespace_nowrap()
        .pl(gutter_width)
        .bg(rgb(0xe7eff6))
        .text_color(rgb(0x54616b))
}
