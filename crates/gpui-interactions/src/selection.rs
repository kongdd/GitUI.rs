use std::ops::RangeInclusive;

/// A range anchor in the host's row identity space, independent of display order.
#[derive(Clone, Copy, Default)]
pub struct RangeSelection {
    anchor: Option<usize>,
    active: Option<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SelectionChange {
    Toggle,
    Range { positions: RangeInclusive<usize>, additive: bool },
}

impl RangeSelection {
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn select(&mut self, row: usize) {
        self.active = Some(row);
        self.anchor = Some(row);
    }

    /// Return a selection change in display positions. An extended selection keeps its anchor.
    pub fn click(
        &mut self,
        row: usize,
        extend: bool,
        additive: bool,
        position: impl Fn(usize) -> usize,
    ) -> SelectionChange {
        if !extend {
            self.select(row);
            return SelectionChange::Toggle;
        }
        self.active = Some(row);
        let anchor = position(*self.anchor.get_or_insert(row));
        let row = position(row);
        SelectionChange::Range { positions: anchor.min(row)..=anchor.max(row), additive }
    }

    /// Entries map new rows to old rows. Either end of a range may disappear.
    pub fn remap(&mut self, previous: &[Option<usize>]) {
        let find = |old| previous.iter().position(|&row| row == Some(old));
        self.anchor = self.anchor.and_then(find);
        self.active = self.active.and_then(find);
    }
}
