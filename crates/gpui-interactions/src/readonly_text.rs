#[cfg(test)]
#[path = "../tests/unit/readonly_text.rs"]
mod tests;

use std::ops::Range;

use gpui::{App, ClipboardItem, HighlightStyle, SharedString, Window};
use gpui_base::{TextSelection, input::Copy};

// gpui-base drops whitespace-only selection items before joining rows.
const BLANK_MARK: char = '\u{2063}';
const SPACE_GUARD: char = '\u{2060}';
const COPY_MARKS: [char; 2] = [BLANK_MARK, SPACE_GUARD];
const BLANK_CELL: char = '\u{a0}';

pub(super) fn display_text(mut text: SharedString, tab_width: usize) -> SharedString {
    if tab_width > 0 && text.contains('\t') {
        text = text.replace('\t', &" ".repeat(tab_width)).into();
    }
    if text.is_empty() {
        // Give the selection painter one cell without adding a copied space.
        String::from_iter([BLANK_MARK, BLANK_CELL]).into()
    } else if whitespace_only(&text) {
        // A cross-line drag may include just one edge of this row.
        format!("{SPACE_GUARD}{text}{SPACE_GUARD}").into()
    } else {
        escape_copy_marks(text)
    }
}

pub(super) fn display_highlights<'a>(
    text: &'a str,
    tab_width: usize,
    highlights: impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a,
) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + 'a {
    let mut last = 0;
    let mut extra = if whitespace_only(text) { SPACE_GUARD.len_utf8() } else { 0 };
    let mut offset = move |end| {
        extra += text[last..end]
            .chars()
            .map(|ch| match ch {
                '\t' => tab_width.saturating_sub(1),
                BLANK_MARK | SPACE_GUARD => ch.len_utf8(),
                _ => 0,
            })
            .sum::<usize>();
        last = end;
        end + extra
    };
    highlights.map(move |(range, style)| (offset(range.start)..offset(range.end), style))
}

fn whitespace_only(text: &str) -> bool {
    !text.is_empty() && text.trim().is_empty()
}

/// Handle pointer-selection copy at the host root, including selections across text views.
pub fn copy_selection(_: &Copy, window: &mut Window, cx: &mut App) {
    let text = TextSelection::selected_text(window, cx);
    if text.is_empty() {
        cx.propagate();
    } else {
        cx.write_to_clipboard(ClipboardItem::new_string(copy_text(text)));
    }
}

pub(super) fn copy_text(mut text: String) -> String {
    if text.contains(COPY_MARKS) {
        text = restore_blank_rows(&text);
        if text.is_empty() {
            text.push('\n');
        }
    }
    text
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

// The copy handler decodes these invisible markers in every selected run.
fn escape_copy_marks(text: SharedString) -> SharedString {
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
    escaped.into()
}
