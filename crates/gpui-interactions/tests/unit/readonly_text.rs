use super::{HighlightStyle, Range, display_highlights, display_text};

fn highlighted_text(text: &str, ranges: &[Range<usize>]) -> Vec<String> {
    let display = display_text(text.to_owned().into(), 4);
    let styles = ranges.iter().cloned().map(|range| (range, HighlightStyle::default()));
    display_highlights(text, 4, styles).map(|(range, _)| display[range].to_owned()).collect()
}

#[test]
fn highlights_follow_expanded_tabs_and_escaped_copy_marks() {
    assert_eq!(highlighted_text("\t中\u{2063}字", &[0..1, 1..4, 7..10]), ["    ", "中", "字"]);
}

#[test]
fn whitespace_highlights_exclude_copy_guards() {
    let leading_tab = 0..1;
    assert_eq!(highlighted_text("\t ", &[leading_tab]), ["    "]);
}
