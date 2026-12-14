use gpui_interactions::{RangeSelection, SelectionChange};

#[test]
fn ranges_follow_display_positions_and_keep_the_anchor() {
    let mut selection = RangeSelection::default();
    let position = |row| [2, 0, 3, 1][row];
    assert_eq!(selection.click(0, false, false, position), SelectionChange::Toggle);
    assert_eq!(
        selection.click(1, true, false, position),
        SelectionChange::Range { positions: 0..=2, additive: false },
    );
    assert_eq!(selection.active(), Some(1));
    assert_eq!(
        selection.click(2, true, true, position),
        SelectionChange::Range { positions: 2..=3, additive: true },
    );
    assert_eq!(selection.active(), Some(2));
    selection.remap(&[Some(2), Some(0)]);
    assert_eq!(selection.active(), Some(0));
}

#[test]
fn shift_without_an_anchor_starts_at_the_clicked_row() {
    let mut selection = RangeSelection::default();
    assert_eq!(
        selection.click(3, true, true, |row| row),
        SelectionChange::Range { positions: 3..=3, additive: true },
    );
    assert_eq!(
        selection.click(1, true, false, |row| row),
        SelectionChange::Range { positions: 1..=3, additive: false },
    );
}

#[test]
fn non_shift_click_moves_the_anchor_after_a_range() {
    let mut selection = RangeSelection::default();
    selection.click(0, false, false, |row| row);
    selection.click(4, true, false, |row| row);
    assert_eq!(selection.click(3, false, true, |row| row), SelectionChange::Toggle);
    assert_eq!(
        selection.click(4, true, false, |row| row),
        SelectionChange::Range { positions: 3..=4, additive: false },
    );
}

#[test]
fn a_refresh_remaps_the_anchor_or_falls_back_to_the_clicked_row() {
    let mut selection = RangeSelection::default();
    selection.click(1, false, false, |row| row);
    selection.remap(&[Some(1), None, Some(0)]);
    assert_eq!(
        selection.click(2, true, false, |row| row),
        SelectionChange::Range { positions: 0..=2, additive: false },
    );

    selection.remap(&[Some(1), Some(2)]);
    assert_eq!(
        selection.click(1, true, false, |row| row),
        SelectionChange::Range { positions: 1..=1, additive: false },
    );
}
