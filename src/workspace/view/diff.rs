use std::ops::Range;

use gitui_rs::patch::{self, Kind, Line, MarkdownLine, Patch, SplitRow, Token, VISIBLE_LINES};
use gpui::{
    Div, FontStyle, FontWeight, HighlightStyle, IntoElement, Stateful, StrikethroughStyle,
    StyledText, UnderlineStyle, combine_highlights, div, prelude::*, px, rgb,
};

use super::{BORDER, MUTED, PAPER, column, notice, row};

pub(super) fn view(patch: &Patch, split: bool, rendered: bool) -> impl IntoElement {
    let mut lines = patch::lines(patch.text());
    let visible: Vec<_> = lines.by_ref().take(VISIBLE_LINES).collect();
    let body = if split {
        split_view(patch, &visible, rendered).into_any_element()
    } else {
        let rows = visible.iter().enumerate().map(|(index, line)| {
            code_row(line, patch, index, line.kind == Kind::Removed, [line.old, line.new], rendered)
        });
        diff_pane("patch", rows).into_any_element()
    };
    column()
        .font_family("Menlo")
        .text_size(px(11.))
        .line_height(px(17.))
        .whitespace_nowrap()
        .child(body)
        .when(lines.next().is_some(), |body| body.child(notice("Preview truncated")))
}

fn split_view(patch: &Patch, lines: &[Line<'_>], rendered: bool) -> Div {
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
                        patch,
                        index,
                        old,
                        [if old { line.old } else { line.new }],
                        rendered,
                    )
                }
            });
            diff_pane(id, cells).flex_1().min_w_0()
        }),
    )
}

fn diff_pane(id: &'static str, rows: impl IntoIterator<Item = Div>) -> Stateful<Div> {
    column().id(id).overflow_x_scroll().child(column().min_w_full().flex_shrink_0().children(rows))
}

fn code_row<const N: usize>(
    line: &Line<'_>,
    patch: &Patch,
    index: usize,
    old: bool,
    numbers: [Option<usize>; N],
    rendered: bool,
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
        .child(div().w(px(18.)).flex_shrink_0().text_center().text_color(rgb(ink)).child(marker))
        .child(match rendered.then(|| patch.markdown(index, old)).flatten() {
            Some(line) => markdown(line, highlight).into_any_element(),
            None => code(line.text, patch.tokens(index, old), patch.changed(index), highlight)
                .into_any_element(),
        })
}

fn code(text: &str, tokens: &[Token], span: Range<usize>, highlight: u32) -> StyledText {
    let colors = tokens.iter().map(|token| {
        let style = HighlightStyle {
            font_style: token.italic.then_some(FontStyle::Italic),
            ..rgb(token.color).into()
        };
        (token.range.clone(), style)
    });
    styled_line(text, colors, span, highlight)
}

fn markdown(line: &MarkdownLine, highlight: u32) -> Div {
    let colors = line.runs.iter().map(|(range, style)| {
        let color = if style.link {
            Some(rgb(0x175ca2))
        } else if style.code {
            Some(rgb(0x704086))
        } else if style.quote {
            Some(rgb(0x4d5965))
        } else {
            None
        };
        let highlight = HighlightStyle {
            color: color.map(Into::into),
            font_style: style.italic.then_some(FontStyle::Italic),
            font_weight: (style.heading > 0 || style.bold).then_some(FontWeight::BOLD),
            underline: style
                .link
                .then_some(UnderlineStyle { thickness: px(1.), ..Default::default() }),
            strikethrough: style
                .strike
                .then_some(StrikethroughStyle { thickness: px(1.), ..Default::default() }),
            ..Default::default()
        };
        (range.clone(), highlight)
    });
    let heading = line.runs.first().map_or(0, |(_, style)| style.heading);
    let code = line
        .runs
        .iter()
        .filter(|(_, style)| style.code)
        .map(|(range, _)| (range.clone(), "Menlo".into()));
    div()
        .font_family(".SystemUIFont")
        .text_size(px(match heading {
            0 => 12.,
            1 | 2 => 14.,
            _ => 13.,
        }))
        .child(
            styled_line(&line.text, colors, line.changed.clone(), highlight)
                .with_font_family_overrides(expand_tabs(&line.text, code)),
        )
}

fn styled_line(
    text: &str,
    colors: impl Iterator<Item = (Range<usize>, HighlightStyle)>,
    span: Range<usize>,
    highlight: u32,
) -> StyledText {
    let styled = StyledText::new(text.replace('\t', "    "));
    if span.is_empty() {
        return styled.with_highlights(expand_tabs(text, colors));
    }
    let changed =
        HighlightStyle { background_color: Some(rgb(highlight).into()), ..Default::default() };
    styled.with_highlights(expand_tabs(text, combine_highlights(colors, [(span, changed)])))
}

fn expand_tabs<'a, T: 'a>(
    text: &'a str,
    highlights: impl Iterator<Item = (Range<usize>, T)> + 'a,
) -> impl Iterator<Item = (Range<usize>, T)> + 'a {
    let (mut last, mut extra) = (0, 0);
    let mut offset = move |end| {
        extra += 3 * text[last..end].bytes().filter(|byte| *byte == b'\t').count();
        last = end;
        end + extra
    };
    highlights.map(move |(range, style)| (offset(range.start)..offset(range.end), style))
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
