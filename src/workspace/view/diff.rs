#[cfg(test)]
#[path = "../../../tests/workspace/diff_layout.rs"]
mod tests;

use std::{cell::Cell, ops::Range, rc::Rc};

use gitui_rs::patch::{self, Kind, Line, Patch, ReviewLocation, SplitRow, Token, VISIBLE_LINES};
use gpui::{
    App, ClipboardItem, Div, FontStyle, FontWeight, HighlightStyle, Pixels, Stateful,
    UnderlineStyle, Window, combine_highlights, div, prelude::*, px, rgb,
};
use gpui_base::{SelectableText, TextSelection, input::Copy};

use super::{BORDER, PAPER, column, notice, row};

const LINE_HEIGHT: f32 = 15.;
const NOTE_HEIGHT: f32 = 14.;
const HUNK_HEIGHT: f32 = 21.;
const GUTTER_PADDING: f32 = 4.;
const DIGIT_WIDTH: f32 = 7.; // Rounded up for 11 px Menlo.
const GUTTER: u32 = 0xf1f3f4;
// gpui-base drops whitespace-only selection items before joining rows.
const BLANK_MARK: char = '\u{2063}';
const SPACE_GUARD: char = '\u{2060}';
const COPY_MARKS: [char; 2] = [BLANK_MARK, SPACE_GUARD];
const BLANK_CELL: char = '\u{a0}';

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
    let mut text = TextSelection::selected_text(window, cx);
    if text.is_empty() {
        cx.propagate();
        return;
    }
    if text.contains(COPY_MARKS) {
        text = restore_blank_rows(&text);
        if text.is_empty() {
            text.push('\n');
        }
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

fn restore_blank_rows(text: &str) -> String {
    let mut restored = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if !COPY_MARKS.contains(&ch) || chars.next_if_eq(&ch).is_some() {
            restored.push(ch);
        } else if ch == BLANK_MARK {
            chars.next_if_eq(&BLANK_CELL);
        }
    }
    restored
}

// The workspace copy handler decodes these invisible markers in every selected run.
pub(super) fn escape_copy_marks(text: String) -> String {
    if !text.contains(COPY_MARKS) {
        return text;
    }
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        escaped.push(ch);
        if COPY_MARKS.contains(&ch) {
            escaped.push(ch);
        }
    }
    escaped
}

#[derive(Clone, Copy)]
struct PatchView<'a> {
    patch: &'a Patch,
    pressed: &'a Rc<Cell<Option<ReviewLocation>>>,
    first_line: u64,
}

impl PatchView<'_> {
    // Rows identify the target; a single popup on the patch handles the press.
    fn target<E: InteractiveElement>(self, row: E, line: &Line, old: bool) -> E {
        let Some(chunk) = line.chunk else { return row };
        let pressed = self.pressed.clone();
        let location = chunk.location(line, old);
        row.on_mouse_down(gpui::MouseButton::Right, move |_, _, _| pressed.set(Some(location)))
    }

    fn selectable(self, index: usize, mut text: String) -> SelectableText {
        let order = self.first_line + index as u64;
        if text.is_empty() {
            // Give the selection painter one cell without adding a copied space.
            text.extend([BLANK_MARK, BLANK_CELL]);
        } else if text.trim().is_empty() {
            // A cross-line drag may include just one edge of this row.
            text.insert(0, SPACE_GUARD);
            text.push(SPACE_GUARD);
        } else {
            text = escape_copy_marks(text);
        }
        SelectableText::new(("diff-line", order), text).document_order(order)
    }
}

pub(super) fn view(
    patch: &Patch,
    file_row: usize,
    split: bool,
    pending: Option<&str>,
    render: Option<Controls<'_>>,
    pressed: &Rc<Cell<Option<ReviewLocation>>>,
) -> Stateful<Div> {
    let mut lines = patch.lines();
    let visible: Vec<_> = lines.by_ref().take(VISIBLE_LINES).collect();
    // Leave two ranges per file so a drag inside one split pane stays in that pane.
    let source =
        PatchView { patch, first_line: file_row as u64 * 2 * VISIBLE_LINES as u64, pressed };
    let omitted = lines.next();
    // A truncated hunk may contain edits that the user cannot see.
    let cutoff = if omitted.as_ref().is_some_and(|line| !is_hunk_header(line)) {
        visible.iter().rposition(is_hunk_header).unwrap_or(visible.len())
    } else {
        visible.len()
    };
    let controls = HunkControls { render, cutoff };
    let hidden = pending.and_then(|header| hidden_hunk(&visible, header)).unwrap_or_default();
    let body = if split {
        split_view(source, &visible, controls, &hidden)
    } else {
        unified_view(source, &visible, controls, &hidden)
    };
    column()
        .id(("patch", file_row))
        .when(visible.last().is_some_and(|line| patch.is_binary_summary(line)), |view| {
            view.pb(px(5.))
        })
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

fn gutter_width(max: usize) -> Pixels {
    let digits = max.checked_ilog10().unwrap_or(0) + 1;
    px(2. * GUTTER_PADDING + digits as f32 * DIGIT_WIDTH)
}

fn line_number_maxima(lines: &[Line<'_>]) -> [Option<usize>; 2] {
    lines.iter().fold([None, None], |[old, new], line| [old.max(line.old), new.max(line.new)])
}

fn unified_gutters(lines: &[Line<'_>]) -> [Option<Pixels>; 2] {
    let [old, new] = line_number_maxima(lines);
    let preamble = lines.iter().take_while(|line| !is_hunk_header(line));
    let has_mode = |prefix| preamble.clone().any(|line| line.text.starts_with(prefix));
    [
        (!has_mode("new file mode ") && (old.is_some() || new.is_some()))
            .then(|| gutter_width(old.unwrap_or(0))),
        (!has_mode("deleted file mode ")).then(|| gutter_width(new.unwrap_or(0))),
    ]
}

fn unified_view(
    source: PatchView<'_>,
    lines: &[Line<'_>],
    controls: HunkControls<'_>,
    hidden: &Range<usize>,
) -> Div {
    let gutters = unified_gutters(lines);
    let width = gutters.into_iter().flatten().sum();
    let rows = lines.iter().enumerate().filter(|(index, _)| !hidden.contains(index));
    column().min_w_0().whitespace_normal().children(rows.map(|(index, line)| {
        let row = if let Some(render) = controls.at(index, line) {
            note(width, HUNK_HEIGHT)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .cursor_text()
                        .child(source.selectable(index, line.text.to_owned())),
                )
                .child(render(index, line.text))
        } else {
            code_row(line, source, index, line.kind == Kind::Removed, gutters, true)
        };
        source.target(row, line, line.kind == Kind::Removed)
    }))
}

fn split_view(
    source: PatchView<'_>,
    lines: &[Line<'_>],
    controls: HunkControls<'_>,
    hidden: &Range<usize>,
) -> Div {
    let [old_max, new_max] = line_number_maxima(lines);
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
                        let buttons =
                            source.target(render(index, lines[index].text), &lines[index], false);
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
    let panes = [("patch-old", true, old_max), ("patch-new", false, new_max)];
    row()
        .relative()
        .items_start()
        .gap_x(px(1.))
        .bg(rgb(BORDER))
        .whitespace_nowrap()
        .children(panes.map(|(id, old, max)| {
            let gutter_width = gutter_width(max.unwrap_or(0));
            let first_line = source.first_line + if old { 0 } else { VISIBLE_LINES as u64 };
            let source = PatchView { first_line, ..source };
            let gutters = [old.then_some(gutter_width), (!old).then_some(gutter_width)];
            let cells = rows.iter().map(|(row, height)| match *row {
                SplitRow::Note(index) => {
                    let note = note(gutter_width, *height).when(old, |note| {
                        note.cursor_text()
                            .child(source.selectable(index, lines[index].text.to_owned()))
                    });
                    source.target(note, &lines[index], old)
                }
                SplitRow::Code(left, right) => {
                    let Some(index) = (if old { left } else { right }) else {
                        return div().h(px(LINE_HEIGHT)).bg(rgb(GUTTER));
                    };
                    let row = code_row(&lines[index], source, index, old, gutters, false);
                    source.target(row, &lines[index], old)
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
    gutters: [Option<Pixels>; 2],
    wrap: bool,
) -> Div {
    let changed = source.patch.changed(index);
    let (background, highlight) = match line.kind {
        Kind::Added if changed.is_empty() => (0xb8efbd, 0xb8efbd),
        Kind::Added => (0xdff8e3, 0xb7e9bd),
        Kind::Removed => (0xfce1e0, 0xf4c1bf),
        Kind::Context => (PAPER, PAPER),
        Kind::Note => {
            return note(gutters.into_iter().flatten().sum(), NOTE_HEIGHT)
                .cursor_text()
                .child(source.selectable(index, line.text.to_owned()));
        }
    };
    let tokens = source.patch.tokens(index, old);
    let numbers = [line.old, line.new].into_iter().zip(gutters);
    row()
        .items_start()
        .min_h(px(LINE_HEIGHT))
        .flex_shrink_0()
        .bg(rgb(background))
        .children(numbers.filter_map(|(number, width)| width.map(|width| gutter(number, width))))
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
        return styled.highlights(display_highlights(text, colors));
    }
    let changed =
        HighlightStyle { background_color: Some(rgb(highlight).into()), ..Default::default() };
    let spans = spans.iter().cloned().map(|span| (span, changed));
    styled.highlights(display_highlights(text, combine_highlights(colors, spans)))
}

fn display_highlights<'a>(
    text: &'a str,
    highlights: impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a,
) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a {
    let mut last = 0;
    let mut extra =
        if !text.is_empty() && text.trim().is_empty() { SPACE_GUARD.len_utf8() } else { 0 };
    let mut offset = move |end| {
        extra += text[last..end]
            .chars()
            .map(|ch| match ch {
                '\t' => 3,
                BLANK_MARK | SPACE_GUARD => ch.len_utf8(),
                _ => 0,
            })
            .sum::<usize>();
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
