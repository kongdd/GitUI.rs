use std::{ops::Range, rc::Rc};

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, HighlightStyle, Hitbox,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, Pixels, SharedString,
    StyledText, TextLayout, Window, fill, point, px, rgb, size,
};
use gpui_base::{SelectableText, Theme};

use crate::{
    TextNavigation,
    navigation::LineId,
    readonly_text::{display_highlights, display_text},
};

pub const CARET_COLOR: u32 = 0x245b91;

/// A selectable, optionally wrapped line in a read-only text document.
pub struct SelectableLine {
    selectable: SelectableText,
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    blank: bool,
    navigation: Rc<TextNavigation>,
    row: LineId,
    caret: Option<Bounds<Pixels>>,
    layout: Option<TextLayout>,
}

impl SelectableLine {
    /// Register a line in display order, using increasing `order` values within each pane.
    pub fn new(
        navigation: Rc<TextNavigation>,
        pane: usize,
        order: u64,
        text: impl Into<SharedString>,
    ) -> Self {
        Self::highlighted(navigation, pane, order, text, 0, std::iter::empty())
    }

    /// Highlight sorted, non-overlapping byte ranges in the source text.
    /// A nonzero `tab_width` expands each tab to that many spaces.
    pub fn highlighted(
        navigation: Rc<TextNavigation>,
        pane: usize,
        order: u64,
        text: impl Into<SharedString>,
        tab_width: usize,
        highlights: impl Iterator<Item = (Range<usize>, HighlightStyle)>,
    ) -> Self {
        let text = text.into();
        let blank = text.is_empty();
        let highlights: Vec<_> = display_highlights(&text, tab_width, highlights).collect();
        let text = display_text(text, tab_width);
        let selectable = SelectableText::new(("selectable-line", order), text.clone())
            .document_order(order)
            .highlights(highlights.iter().cloned());
        let row = LineId { pane, order };
        navigation.add_row(row, text.clone());
        Self { selectable, blank, text, highlights, navigation, row, caret: None, layout: None }
    }

    fn text_layout(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> TextLayout {
        // SelectableText does not expose its layout. Shape only the rows needed
        // by the keyboard caret or selection, with the same runs and width.
        let text =
            StyledText::new(self.text.clone()).with_highlights(self.highlights.iter().cloned());
        let layout = text.layout().clone();
        text.into_any_element().prepaint_as_root(
            bounds.origin,
            size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::MinContent),
            window,
            cx,
        );
        layout
    }

    fn paint_keyboard_selection(&self, window: &mut Window, cx: &App) {
        let Some(layout) = &self.layout else { return };
        let Some((start, end)) = self.navigation.selection_positions(self.row, layout) else {
            return;
        };
        let Some(line) = layout.line_layout_for_index(0) else { return };
        let origin = layout.bounds().origin;
        let height = layout.line_height();
        if height <= px(0.) {
            return;
        }
        let row_at = |y: Pixels| ((y - origin.y) / height).round() as usize;
        let (first, last) = (row_at(start.y), row_at(end.y));
        let color = Theme::global(cx).tokens.colors.selection;
        let edges = line
            .wrap_boundaries()
            .iter()
            .map(|edge| line.runs()[edge.run_ix].glyphs[edge.glyph_ix].position.x);
        let mut left = px(0.);
        for (row, right) in edges.chain([line.unwrapped_layout.width]).enumerate().take(last + 1) {
            let width = right - std::mem::replace(&mut left, right);
            if row < first {
                continue;
            }
            let x = if row == first { start.x } else { origin.x };
            let right = if row == last { end.x } else { origin.x + width };
            let width = right - x;
            if width > px(0.) || row != last || first == last {
                // Mark an empty row without using the width of its copy placeholders.
                let width = if self.blank {
                    line.font_size() / 2.
                } else if width > px(0.) {
                    width
                } else {
                    px(3.)
                };
                let from = point(x, origin.y + height * row);
                window.paint_quad(fill(Bounds::new(from, size(width, height)), color));
            }
        }
    }
}

impl Element for SelectableLine {
    type RequestLayoutState = <SelectableText as Element>::RequestLayoutState;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        self.selectable.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.selectable.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selection: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.layout = self
            .navigation
            .needs_layout(self.row, window)
            .then(|| self.text_layout(bounds, window, cx));
        self.caret = self.layout.as_ref().and_then(|layout| {
            if !self.navigation.shows_caret(self.row, window) {
                return None;
            }
            self.navigation.resolve(self.row, layout.clone(), self.text.clone(), self.blank, window)
        });
        self.selectable.prepaint(id, inspector, bounds, selection, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selection: &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_keyboard_selection(window, cx);
        self.selectable.paint(id, inspector, bounds, selection, hitbox, window, cx);
        if let Some(caret) = self.caret
            && self.navigation.caret_visible(window)
            && selection.snapshot(cx).is_none()
        {
            window.paint_quad(fill(caret, rgb(CARET_COLOR)));
        }
        let (navigation, row, hitbox) = (self.navigation.clone(), self.row, hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if event.button != MouseButton::Left {
                return;
            }
            if phase.capture() {
                navigation.clear(row, window);
            } else if hitbox.bounds.contains(&event.position)
                && hitbox.is_hovered_at(event.position, window)
            {
                let at = (event.click_count == 1 && !event.modifiers.shift)
                    .then_some(event.position - hitbox.bounds.origin);
                navigation.press(row, at, window, cx);
            }
        });
    }
}
