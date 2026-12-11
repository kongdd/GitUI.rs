use std::ops::RangeInclusive;

/// A range anchor in the host's row identity space, independent of display order.
#[derive(Clone, Copy, Default)]
pub struct RangeSelection {
    anchor: Option<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SelectionChange {
    Toggle,
    Range { positions: RangeInclusive<usize>, additive: bool },
}

impl RangeSelection {
    /// Return a selection change in display positions. An extended selection keeps its anchor.
    pub fn click(
        &mut self,
        row: usize,
        extend: bool,
        additive: bool,
        position: impl Fn(usize) -> usize,
    ) -> SelectionChange {
        if !extend {
            self.anchor = Some(row);
            return SelectionChange::Toggle;
        }
        let anchor = position(*self.anchor.get_or_insert(row));
        let row = position(row);
        SelectionChange::Range { positions: anchor.min(row)..=anchor.max(row), additive }
    }

    /// Keep the anchor on the same row after a data refresh. Entries map new rows to old rows.
    pub fn remap(&mut self, previous: &[Option<usize>]) {
        self.anchor =
            self.anchor.and_then(|anchor| previous.iter().position(|&row| row == Some(anchor)));
    }
}
