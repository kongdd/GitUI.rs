use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui::{
    Action, App, Bounds, ClipboardItem, Div, ElementId, FocusHandle, Pixels, Point, ScrollHandle,
    SharedString, Stateful, Task, TextLayout, WeakFocusHandle, Window, point, prelude::*, px, size,
};
use gpui_base::{TextSelection, Theme, input::Copy};

use crate::readonly_text::copy_text;

struct CursorState {
    focus: FocusHandle,
    menu_focus: RefCell<Option<WeakFocusHandle>>,
    location: Cell<Option<Location>>,
    anchor: Cell<Option<TextPoint>>,
    visible: Cell<bool>,
    blink: RefCell<Option<Task<()>>>,
    panes: Vec<ScrollHandle>,
}

impl CursorState {
    fn menu_focused(&self, window: &Window) -> bool {
        self.menu_focus
            .borrow()
            .as_ref()
            .and_then(WeakFocusHandle::upgrade)
            .is_some_and(|focus| focus.is_focused(window))
    }

    fn restart_blink(self: &Rc<Self>, window: &Window, cx: &App) {
        self.visible.set(true);
        self.blink.take();
        let policy = cx.try_global::<Theme>().map(|theme| theme.cursor_blink).unwrap_or_default();
        let Some(interval) = policy.interval() else { return };
        let state = Rc::downgrade(self);
        let executor = cx.background_executor().clone();
        let deadline = policy.idle_timeout().map(|timeout| executor.now() + timeout);
        self.blink.replace(Some(window.spawn(cx, async move |cx| {
            loop {
                executor.timer(interval).await;
                let Some(state) = state.upgrade() else { break };
                let keep_blinking = cx.update(|window, _| {
                    let focused = state.focus.is_focused(window) || state.menu_focused(window);
                    let keep_blinking = focused && deadline.is_none_or(|end| executor.now() < end);
                    state.visible.set(!keep_blinking || !state.visible.get());
                    if focused {
                        window.refresh();
                    }
                    keep_blinking
                });
                if !matches!(keep_blinking, Ok(true)) {
                    break;
                }
            }
        })));
    }
}

/// Coordinates a read-only caret across selectable lines in one view.
pub struct TextNavigation {
    state: Rc<CursorState>,
    rows: RefCell<Vec<(LineId, SharedString)>>,
    active: RefCell<Option<ActiveLine>>,
    scroll: Option<ScrollHandle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineId {
    pub(crate) pane: usize,
    pub(crate) order: u64,
}

#[derive(Clone, Copy)]
struct TextPoint {
    row: LineId,
    caret: Caret,
}

impl TextPoint {
    fn key(self) -> (u64, usize) {
        (self.row.order, self.caret.offset)
    }
}

#[derive(Clone, Copy)]
struct Location {
    row: LineId,
    placement: Placement,
    column: Option<Pixels>,
    reveal: bool,
}

#[derive(Clone, Copy)]
enum Placement {
    At(Point<Pixels>),
    Edge { end: bool },
    Caret(Caret),
}

#[derive(Clone, Copy)]
pub enum TextMotion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    DocumentStart,
    DocumentEnd,
}

impl TextMotion {
    fn backward(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
}

impl TextNavigation {
    /// Create during render, with a stable key for the displayed document and pane layout.
    pub fn new(
        key: impl Into<ElementId>,
        horizontal_panes: usize,
        scroll: Option<ScrollHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Self> {
        let state = window.use_keyed_state(key, cx, |_, cx| {
            Rc::new(CursorState {
                focus: cx.focus_handle(),
                menu_focus: RefCell::default(),
                location: Cell::new(None),
                anchor: Cell::new(None),
                visible: Cell::new(true),
                blink: RefCell::default(),
                panes: (0..horizontal_panes).map(|_| ScrollHandle::new()).collect(),
            })
        });
        Rc::new(Self {
            state: state.read(cx).clone(),
            rows: RefCell::default(),
            active: RefCell::default(),
            scroll,
        })
    }

    /// Handle keyboard navigation, Shift selection (including ⌘⇧↑/↓ on macOS), and copy.
    pub fn bind(self: &Rc<Self>, view: Stateful<Div>) -> Stateful<Div> {
        let copy = self.clone();
        let navigation = self.clone();
        view.track_focus(&self.state.focus)
            .on_action(move |_: &Copy, window, cx| {
                if let Some(text) = copy.selected_text(window) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                } else {
                    cx.propagate();
                }
            })
            .on_key_down(move |event, window, cx| {
                let mut motion = match event.keystroke.key.as_str() {
                    "left" => TextMotion::Left,
                    "right" => TextMotion::Right,
                    "up" => TextMotion::Up,
                    "down" => TextMotion::Down,
                    "home" => TextMotion::Home,
                    "end" => TextMotion::End,
                    _ => return,
                };
                let mut modifiers = event.keystroke.modifiers;
                let extend = std::mem::take(&mut modifiers.shift);
                if extend && modifiers.platform && cx.platform_info().is_mac() {
                    motion = match motion {
                        TextMotion::Up => TextMotion::DocumentStart,
                        TextMotion::Down => TextMotion::DocumentEnd,
                        _ => return,
                    };
                    modifiers.platform = false;
                }
                if !modifiers.modified() && navigation.move_caret(motion, extend, window, cx) {
                    cx.stop_propagation();
                }
            })
    }

    /// Forward a host action to the caret, propagating it if the document does not handle it.
    pub fn on_motion<A: Action>(
        self: &Rc<Self>,
        motion: TextMotion,
    ) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
        let navigation = self.clone();
        move |_, window, cx| {
            if !navigation.step(motion, window, cx) {
                cx.propagate();
            }
        }
    }

    /// Attach to the horizontal scroller for a pane reserved in [`Self::new`].
    pub fn pane_scroll(&self, pane: usize) -> &ScrollHandle {
        &self.state.panes[pane]
    }

    pub(crate) fn add_row(&self, row: LineId, text: SharedString) {
        self.rows.borrow_mut().push((row, text));
    }

    fn selection(&self) -> Option<Range<TextPoint>> {
        let anchor = self.state.anchor.get()?;
        let Location { row, placement: Placement::Caret(caret), .. } = self.state.location.get()?
        else {
            return None;
        };
        let head = TextPoint { row, caret };
        if anchor.row.pane != row.pane || anchor.key() == head.key() {
            return None;
        }
        Some(if anchor.key() < head.key() { anchor..head } else { head..anchor })
    }

    /// Return the keyboard selection, joining its lines with newlines.
    /// Pointer selection is available separately through `gpui_base::TextSelection`.
    pub fn selected_text(&self, window: &Window) -> Option<String> {
        if !self.state.focus.is_focused(window) {
            return None;
        }
        let range = self.selection()?;
        let rows = self.rows.borrow();
        let mut text = String::new();
        for (row, line) in
            rows.iter().filter(|(row, _)| row.in_span(range.start.row, range.end.row))
        {
            if *row != range.start.row {
                text.push('\n');
            }
            let start = if *row == range.start.row { range.start.caret.offset } else { 0 };
            let end = if *row == range.end.row { range.end.caret.offset } else { line.len() };
            text.push_str(line.get(start..end)?);
        }
        Some(copy_text(text))
    }

    pub(crate) fn selection_positions(
        &self,
        row: LineId,
        layout: &TextLayout,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let range = self.selection()?;
        // A selection ending at byte zero includes the preceding newline, not this row.
        if !row.in_span(range.start.row, range.end.row)
            || (row == range.end.row && range.end.caret.offset == 0)
        {
            return None;
        }
        let bounds = layout.bounds();
        let start = if row == range.start.row {
            range.start.caret.position(layout)?
        } else {
            bounds.origin
        };
        let end = if row == range.end.row {
            range.end.caret.position(layout)?
        } else {
            layout.position_for_index(layout.line_layout_for_index(0)?.len())?
        };
        Some((start, end))
    }

    /// Keep displaying the caret while this context menu owns keyboard focus.
    pub fn preserve_for_menu(&self, focus: &FocusHandle) {
        self.state.menu_focus.replace(Some(focus.downgrade()));
    }

    pub(crate) fn caret_visible(&self, window: &Window) -> bool {
        self.state.visible.get() || self.state.menu_focused(window)
    }

    pub(crate) fn shows_caret(&self, row: LineId, window: &Window) -> bool {
        self.state.location.get().is_some_and(|location| location.row == row)
            && (self.state.focus.is_focused(window) || self.state.menu_focused(window))
    }

    pub(crate) fn needs_layout(&self, row: LineId, window: &Window) -> bool {
        self.shows_caret(row, window)
            || (self.state.focus.is_focused(window) || self.state.menu_focused(window))
                && self
                    .state
                    .anchor
                    .get()
                    .zip(self.state.location.get())
                    .is_some_and(|(anchor, head)| row.in_span(anchor.row, head.row))
    }

    pub(crate) fn clear(&self, row: LineId, window: &mut Window) {
        if self.state.location.get().is_some_and(|location| location.row == row)
            && !self.state.menu_focused(window)
        {
            self.state.location.set(None);
            self.state.anchor.set(None);
            self.state.blink.take();
            window.refresh();
        }
    }

    pub(crate) fn press(
        &self,
        row: LineId,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.state.anchor.set(None);
        self.state.location.set(at.map(|at| Location {
            row,
            placement: Placement::At(at),
            column: None,
            reveal: false,
        }));
        self.state.focus.focus(window, cx);
        if at.is_some() {
            self.state.restart_blink(window, cx);
        }
        window.refresh();
    }

    pub(crate) fn resolve(
        &self,
        row: LineId,
        layout: TextLayout,
        text: SharedString,
        blank: bool,
        window: &mut Window,
    ) -> Option<Bounds<Pixels>> {
        let location = self.state.location.get()?;
        let line = ActiveLine { row, layout, text, blank };
        let caret = line.caret(location.placement)?;
        let position = caret.position(&line.layout)?;
        let bounds = Bounds::new(position, size(px(1.5), line.layout.line_height()));
        self.state.location.set(Some(Location {
            placement: Placement::Caret(caret),
            reveal: false,
            ..location
        }));
        self.active.replace(Some(line));
        if location.reveal {
            self.reveal(row, bounds, window);
        }
        Some(bounds)
    }

    /// Move the caret if this view owns focus, returning whether it handled the key.
    pub fn step(&self, direction: TextMotion, window: &mut Window, cx: &mut App) -> bool {
        self.move_caret(direction, false, window, cx)
    }

    fn move_caret(
        &self,
        direction: TextMotion,
        extend: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(location) =
            self.state.location.get().filter(|_| self.state.focus.is_focused(window))
        else {
            return false;
        };
        let active = self.active.borrow();
        let Some(line) = active.as_ref().filter(|line| line.row == location.row) else {
            return true;
        };
        let collapse =
            (!extend).then(|| self.selection()).flatten().and_then(|range| match direction {
                TextMotion::Left | TextMotion::Up => Some(range.start),
                TextMotion::Right | TextMotion::Down => Some(range.end),
                _ => None,
            });
        let next = match collapse {
            Some(end) => Some(Location {
                row: end.row,
                placement: Placement::Caret(end.caret),
                column: None,
                reveal: true,
            }),
            None => self.shift(line, location, direction),
        };
        if extend {
            if self.state.anchor.get().is_none() {
                self.state.anchor.set(
                    line.caret(location.placement)
                        .map(|caret| TextPoint { row: location.row, caret }),
                );
            }
        } else {
            self.state.anchor.set(None);
        }
        if let Some(next) = next {
            self.state.location.set(Some(next));
        }
        TextSelection::clear(window, cx);
        self.state.restart_blink(window, cx);
        window.refresh();
        true
    }

    fn shift(
        &self,
        line: &ActiveLine,
        location: Location,
        direction: TextMotion,
    ) -> Option<Location> {
        let caret = line.caret(location.placement)?;
        let backward = direction.backward();
        let (placement, column) = match direction {
            TextMotion::Left | TextMotion::Right => (line.horizontal(caret, backward), None),
            TextMotion::Up | TextMotion::Down => {
                let local = caret.position(&line.layout)? - line.layout.bounds().origin;
                let column = location.column.unwrap_or(local.x);
                let height = line.layout.line_height();
                let y = local.y + if backward { -height } else { height };
                let placement =
                    (y >= px(0.) && y < line.height()?).then_some(Placement::At(point(column, y)));
                (placement, Some(column))
            }
            TextMotion::Home | TextMotion::End => {
                let y = caret.position(&line.layout)?.y - line.layout.bounds().top();
                let x = if matches!(direction, TextMotion::Home) { px(0.) } else { Pixels::MAX };
                (Some(Placement::At(point(x, y))), None)
            }
            TextMotion::DocumentStart | TextMotion::DocumentEnd => {
                let end = matches!(direction, TextMotion::DocumentEnd);
                let rows = self.rows.borrow();
                let mut pane = rows.iter().filter(|(row, _)| row.pane == location.row.pane);
                let (row, _) = if end { pane.next_back()? } else { pane.next()? };
                return Some(Location {
                    row: *row,
                    placement: Placement::Edge { end },
                    column: None,
                    reveal: true,
                });
            }
        };
        let (row, placement) = if let Some(placement) = placement {
            (location.row, placement)
        } else {
            let row = self.neighbor(location.row, backward)?;
            let placement = column.map_or(Placement::Edge { end: backward }, |x| {
                Placement::At(point(x, if backward { Pixels::MAX } else { px(0.) }))
            });
            (row, placement)
        };
        Some(Location { row, placement, column, reveal: true })
    }

    fn neighbor(&self, row: LineId, backward: bool) -> Option<LineId> {
        let rows = self.rows.borrow();
        let index = rows.iter().position(|(id, _)| *id == row)?;
        let same_pane = |(id, _): &(LineId, SharedString)| (id.pane == row.pane).then_some(*id);
        if backward {
            rows[..index].iter().rev().find_map(same_pane)
        } else {
            rows[index + 1..].iter().find_map(same_pane)
        }
    }

    fn reveal(&self, row: LineId, caret: Bounds<Pixels>, window: &mut Window) {
        let viewport = window.content_mask().bounds;
        if caret.top() < viewport.top() || caret.bottom() > viewport.bottom() {
            window.request_autoscroll(caret);
        }
        let horizontal = self.state.panes.get(row.pane);
        for (scroll, vertical) in [(horizontal, false), (self.scroll.as_ref(), true)] {
            let Some(scroll) = scroll else { continue };
            let bounds = scroll.bounds();
            let offset = scroll.offset();
            let next = if vertical {
                point(
                    offset.x,
                    offset.y
                        + scroll_delta(caret.top(), caret.bottom(), bounds.top(), bounds.bottom()),
                )
            } else {
                point(
                    offset.x
                        + scroll_delta(caret.left(), caret.right(), bounds.left(), bounds.right()),
                    offset.y,
                )
            };
            if bounds.size.width > px(0.) && next != offset {
                scroll.set_offset(next);
                window.refresh();
            }
        }
    }
}

impl LineId {
    fn in_span(self, first: Self, second: Self) -> bool {
        self.pane == first.pane
            && self.pane == second.pane
            && (first.order.min(second.order)..=first.order.max(second.order)).contains(&self.order)
    }
}

fn scroll_delta(start: Pixels, end: Pixels, min: Pixels, max: Pixels) -> Pixels {
    if start < min { min - start } else { (max - end).min(px(0.)) }
}

struct ActiveLine {
    row: LineId,
    layout: TextLayout,
    text: SharedString,
    blank: bool,
}

impl ActiveLine {
    fn height(&self) -> Option<Pixels> {
        Some(self.layout.line_layout_for_index(0)?.size(self.layout.line_height()).height)
    }

    fn caret(&self, placement: Placement) -> Option<Caret> {
        let layout = &self.layout;
        let line = layout.line_layout_for_index(0)?;
        let height = layout.line_height();
        match placement {
            Placement::Caret(caret) => Some(caret),
            Placement::Edge { end } => Some(Caret {
                offset: if end && !self.blank { line.len() } else { 0 },
                next_row: false,
            }),
            Placement::At(local) => {
                let local = point(local.x, local.y.min(line.size(height).height - px(1.)));
                let offset = if self.blank {
                    0
                } else {
                    line.closest_index_for_position(local, height).unwrap_or_else(|index| index)
                };
                // A wrap boundary can also be the start of the next visual row.
                let next_row = local.y >= line.position_for_index(offset, height)?.y + height;
                Some(Caret { offset, next_row })
            }
        }
    }

    fn horizontal(&self, caret: Caret, backward: bool) -> Option<Placement> {
        if self.blank {
            return None;
        }
        let layout = &self.layout;
        let from = caret.position(layout)?;
        let text = &self.text;
        let offset = text.floor_char_boundary(caret.offset.min(text.len()));
        let candidates = text[..offset].char_indices().rev().map(|(index, _)| index);
        let forward = text[offset..].chars().scan(offset, |index, ch| {
            *index += ch.len_utf8();
            Some(*index)
        });
        let candidate = |offset| {
            let next = Caret { offset, next_row: !backward };
            (next.position(layout)? != from).then_some(Placement::Caret(next))
        };
        if backward {
            candidates.filter_map(candidate).next()
        } else {
            forward.filter_map(candidate).next()
        }
    }
}

#[derive(Clone, Copy)]
struct Caret {
    offset: usize,
    next_row: bool,
}

impl Caret {
    fn position(self, layout: &TextLayout) -> Option<Point<Pixels>> {
        let position = layout.position_for_index(self.offset)?;
        if self.next_row {
            let line = layout.line_layout_for_index(0)?;
            let height = layout.line_height();
            let next = point(layout.bounds().left(), position.y + height);
            if line.index_for_position(next - layout.bounds().origin, height) == Ok(self.offset) {
                return Some(next);
            }
        }
        Some(position)
    }
}
