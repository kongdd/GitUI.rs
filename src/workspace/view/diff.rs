#[cfg(test)]
#[path = "../../../tests/workspace/diff_layout.rs"]
mod tests;

use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line, Patch, SplitRow, Token, VISIBLE_LINES};
use gpui::{
    App, ClipboardItem, Div, FontStyle, FontWeight, HighlightStyle, Pixels, Stateful,
    UnderlineStyle, Window, combine_highlights, div, prelude::*, px, rgb,
};
use gpui_base::{SelectableText, TextSelection, input::Copy};

use super::{BORDER, PAPER, column, notice, row};

const LINE_HEIGHT: f32 = 15.;
const NOTE_HEIGHT: f32 = 14.;
const HUNK_HEIGHT: f32 = 21.;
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

pub(super) fn copy_selection(_: &Copy, window: &mut Window, cx: &mut App) {
    let text = TextSelection::selected_text(window, cx);
    if text.is_empty() {
        cx.propagate();
    } else {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

#[derive(Clone, Copy)]
struct PatchView<'a> {
    patch: &'a Patch,
    first_line: u64,
}

impl PatchView<'_> {
    fn selectable(self, index: usize, text: String) -> SelectableText {
        let order = self.first_line + index as u64;
        SelectableText::new(("diff-line", order), text).document_order(order)
    }
}

pub(super) fn view(
    patch: &Patch,
    file_row: usize,
    split: bool,
    pending: Option<&str>,
    render: Option<Controls<'_>>,
) -> Stateful<Div> {
    // Leave two ranges per file so a drag inside one split pane stays in that pane.
    let source = PatchView { patch, first_line: file_row as u64 * 2 * VISIBLE_LINES as u64 };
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
        split_view(source, &visible, gutter_width, controls, &hidden)
    } else {
        let rows = visible.iter().enumerate().filter(|(index, _)| !hidden.contains(index));
        column().min_w_0().whitespace_normal().children(rows.map(|(index, line)| {
            if let Some(render) = controls.at(index, line) {
                return note(gutter_width, HUNK_HEIGHT)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .cursor_text()
                            .child(source.selectable(index, line.text.to_owned())),
                    )
                    .child(render(index, line.text));
            }
            code_row(line, source, index, line.kind == Kind::Removed, line.new, true, gutter_width)
        }))
    };
    column()
        .id(("patch", file_row))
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
    source: PatchView<'_>,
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
            let height = match row {
                SplitRow::Note(index) => {
                    if let Some(render) = controls.at(index, &lines[index]) {
                        // Keep the buttons fixed while either column scrolls horizontally.
                        let buttons = render(index, lines[index].text);
                        actions.push(buttons.absolute().top(px(top)).right_0().h(px(HUNK_HEIGHT)));
                        HUNK_HEIGHT
                    } else {
                        NOTE_HEIGHT
                    }
                }
                SplitRow::Code(..) => LINE_HEIGHT,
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
            let first_line = source.first_line + if old { 0 } else { VISIBLE_LINES as u64 };
            let source = PatchView { first_line, ..source };
            let cells = rows.iter().map(|(row, height)| match *row {
                SplitRow::Note(index) => note(gutter_width, *height).when(old, |note| {
                    note.cursor_text().child(source.selectable(index, lines[index].text.to_owned()))
                }),
                SplitRow::Code(left, right) => {
                    let Some(index) = (if old { left } else { right }) else {
                        return div().h(px(LINE_HEIGHT)).bg(rgb(GUTTER));
                    };
                    let line = &lines[index];
                    let number = if old { line.old } else { line.new };
                    code_row(line, source, index, old, number, false, gutter_width)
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
    source: PatchView<'_>,
    index: usize,
    old: bool,
    number: Option<usize>,
    wrap: bool,
    gutter_width: Pixels,
) -> Div {
    let changed = source.patch.changed(index);
    let (background, highlight) = match line.kind {
        Kind::Added if changed.is_empty() => (0xb8efbd, 0xb8efbd),
        Kind::Added => (0xdff8e3, 0xb7e9bd),
        Kind::Removed => (0xfce1e0, 0xf4c1bf),
        Kind::Context => (PAPER, PAPER),
        Kind::Note => {
            return note(gutter_width, NOTE_HEIGHT)
                .cursor_text()
                .child(source.selectable(index, line.text.to_owned()));
        }
    };
    let tokens = source.patch.tokens(index, old);
    row()
        .items_start()
        .min_h(px(LINE_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(background))
        .child(gutter(number, gutter_width))
        .child(
            // Keep the selection hitbox in this pane past the last character.
            column().flex_grow(1.).when(wrap, |text| text.flex_1().min_w_0()).cursor_text().child(
                code(
                    source,
                    index,
                    line.text,
                    tokens,
                    changed,
                    highlight,
                    line.kind == Kind::Context,
                ),
            ),
        )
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
    source: PatchView<'_>,
    index: usize,
    text: &str,
    tokens: &[Token],
    spans: &[Range<usize>],
    highlight: u32,
    context: bool,
) -> SelectableText {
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
    let styled = source.selectable(index, text.replace('\t', "    "));
    if spans.is_empty() {
        return styled.highlights(expand_tabs(text, colors));
    }
    let changed =
        HighlightStyle { background_color: Some(rgb(highlight).into()), ..Default::default() };
    let spans = spans.iter().cloned().map(|span| (span, changed));
    styled.highlights(expand_tabs(text, combine_highlights(colors, spans)))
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
        .line_height(px(NOTE_HEIGHT))
        .flex_shrink_0()
        .whitespace_nowrap()
        .pl(gutter_width)
        .bg(rgb(0xe7eff6))
        .text_color(rgb(0x54616b))
}
