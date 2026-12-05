use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line};
use gpui::{Div, HighlightStyle, IntoElement, StyledText, div, prelude::*, px, rgb};

use super::{BORDER, MUTED, PAPER, column, notice, row};

pub(super) fn view(patch: &str) -> impl IntoElement {
    const LIMIT: usize = 800;
    let mut lines = patch::lines(patch);
    let visible: Vec<_> = lines.by_ref().take(LIMIT).collect();
    let spans = patch::replacement_spans(&visible);
    column().id("patch").overflow_x_scroll().child(
        column()
            .min_w_full()
            .flex_shrink_0()
            .font_family("Menlo")
            .text_size(px(11.))
            .line_height(px(17.))
            .whitespace_nowrap()
            .children(
                visible
                    .into_iter()
                    .zip(spans)
                    .map(|(line, span)| code_row(line, span)),
            )
            .when(lines.next().is_some(), |body| {
                body.child(notice("Preview truncated"))
            }),
    )
}

fn code_row(line: Line<'_>, span: Range<usize>) -> Div {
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
        .children([line.old, line.new].into_iter().map(|number| {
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
