use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line, SplitRow};
use gpui::{Div, HighlightStyle, IntoElement, Stateful, StyledText, div, prelude::*, px, rgb};

use super::{BORDER, MUTED, PAPER, column, notice, row};

pub(super) fn view(patch: &str, split: bool) -> impl IntoElement {
    const LIMIT: usize = 800;
    let mut lines = patch::lines(patch);
    let visible: Vec<_> = lines.by_ref().take(LIMIT).collect();
    let spans = patch::replacement_spans(&visible);
    let body = if split {
        split_view(&visible, &spans).into_any_element()
    } else {
        let rows = visible
            .iter()
            .zip(&spans)
            .map(|(line, span)| match line.kind {
                Kind::Note => hunk(line.text),
                _ => code_row(line, span.clone(), [line.old, line.new]),
            });
        diff_pane("patch", rows).into_any_element()
    };
    column()
        .font_family("Menlo")
        .text_size(px(11.))
        .line_height(px(17.))
        .whitespace_nowrap()
        .child(body)
        .when(lines.next().is_some(), |body| {
            body.child(notice("Preview truncated"))
        })
}

fn split_view(lines: &[Line<'_>], spans: &[Range<usize>]) -> Div {
    let rows = patch::split_rows(lines);
    row().items_start().gap_x(px(1.)).bg(rgb(BORDER)).children(
        [("patch-old", true), ("patch-new", false)].map(|(id, old)| {
            let cells = rows.iter().map(|row| match *row {
                SplitRow::Note(index) => hunk(if old { lines[index].text } else { "" }),
                SplitRow::Code(left, right) => {
                    let Some(index) = (if old { left } else { right }) else {
                        return div().h(px(17.)).bg(rgb(0xf0f3f5));
                    };
                    let line = &lines[index];
                    code_row(
                        line,
                        spans[index].clone(),
                        [if old { line.old } else { line.new }],
                    )
                }
            });
            diff_pane(id, cells).flex_1().min_w_0()
        }),
    )
}

fn diff_pane(id: &'static str, rows: impl IntoIterator<Item = Div>) -> Stateful<Div> {
    column()
        .id(id)
        .overflow_x_scroll()
        .child(column().min_w_full().flex_shrink_0().children(rows))
}

fn code_row<const N: usize>(
    line: &Line<'_>,
    span: Range<usize>,
    numbers: [Option<usize>; N],
) -> Div {
    let (background, gutter, ink, highlight, marker) = match line.kind {
        Kind::Added => (0xe4f4e7, 0xd9eedd, 0x24653c, 0xb6e2be, "+"),
        Kind::Removed => (0xfce9e8, 0xf4dddb, 0x993f39, 0xf2bfba, "−"),
        Kind::Context => (PAPER, 0xf0f3f5, MUTED, PAPER, ""),
        Kind::Note => return hunk(line.text),
    };
    row()
        .h(px(17.))
        .flex_shrink_0()
        .bg(rgb(background))
        .children(numbers.into_iter().map(|number| {
            div()
                .w(px(32.))
                .h_full()
                .pr_1()
                .flex_shrink_0()
                .bg(rgb(gutter))
                .text_right()
                .text_color(rgb(MUTED))
                .child(number.map(|n| n.to_string()).unwrap_or_default())
        }))
        .child(
            div()
                .w(px(18.))
                .flex_shrink_0()
                .text_center()
                .text_color(rgb(ink))
                .child(marker),
        )
        .child(code(line.text, span, highlight))
}

fn code(text: &str, span: Range<usize>, highlight: u32) -> StyledText {
    let styled = StyledText::new(text.replace('\t', "    "));
    if span.is_empty() {
        return styled;
    }
    let offset = |index| index + 3 * text[..index].bytes().filter(|byte| *byte == b'\t').count();
    styled.with_highlights([(
        offset(span.start)..offset(span.end),
        HighlightStyle {
            background_color: Some(rgb(highlight).into()),
            ..Default::default()
        },
    )])
}

fn hunk(text: &str) -> Div {
    let label = text.split_once(" @@ ").map_or(text, |(_, context)| context);
    row()
        .h(px(24.))
        .flex_shrink_0()
        .pl(px(64.))
        .bg(rgb(0xe7eef5))
        .border_t_1()
        .border_color(rgb(BORDER))
        .text_color(rgb(MUTED))
        .child(label.to_owned())
}
