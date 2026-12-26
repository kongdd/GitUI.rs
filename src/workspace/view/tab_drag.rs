use gpui::{
    App, Bounds, Context, Entity, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    StyleRefinement, WeakEntity, Window, canvas, fill, point, prelude::*, px, rgb, size,
};

use super::{INK, PAPER, Update, Workspace, WorkspaceHeader, column};
use crate::{
    CloseRepository, CommandPalette, GenerateCommitMessage, OpenRepository, OpenSettings, Refresh,
};

const LINE_COLOR: u32 = 0x0066cc;
const LINE_WIDTH: Pixels = px(2.);

pub struct WorkspaceWindow(pub Entity<Workspace>);

impl Render for WorkspaceWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.0.read(cx);
        let drag = workspace.tab_drag.clone();
        column()
            .relative()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .line_height(px(18.))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && this.0.update(cx, Workspace::dismiss_top_error_banner)
                {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRepository, window, cx| {
                this.0.update(cx, |workspace, cx| workspace.choose(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.0.update(cx, Workspace::open_settings);
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.0.update(cx, |workspace, cx| workspace.show_command_palette(window, cx));
            }))
            .on_action(cx.listener(|this, _: &GenerateCommitMessage, window, cx| {
                this.0.update(cx, |workspace, cx| workspace.generate_message(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| {
                this.0.update(cx, |workspace, cx| workspace.update(Update::Refresh, window, cx));
            }))
            .on_action(cx.listener(|this, _: &CloseRepository, window, cx| {
                this.0
                    .update(cx, |workspace, cx| workspace.close_tab(workspace.active, window, cx));
            }))
            .child(track_drag(drag.clone()))
            .child(workspace.header.clone().cached(WorkspaceHeader::style()))
            .child(self.0.clone().cached(StyleRefinement::default().flex_1().min_h_0().w_full()))
            .child(drag)
    }
}

// Run before the workspace's hover listeners, so dragging does not redraw the tabs.
fn track_drag(drag: Entity<TabDrag>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.capture() && drag.read(cx).press.is_some() {
                    drag.update(cx, |drag, cx| drag.track(event, cx));
                }
            });
        },
    )
    .absolute()
}

struct Press {
    source: u64,
    origin: Point<Pixels>,
    dragging: bool,
}

pub(in crate::workspace) struct TabDrag {
    workspace: WeakEntity<Workspace>,
    press: Option<Press>,
    line: Option<Bounds<Pixels>>,
}

impl TabDrag {
    pub(in crate::workspace) fn new(workspace: WeakEntity<Workspace>) -> Self {
        Self { workspace, press: None, line: None }
    }

    pub(super) fn press(&mut self, source: u64, origin: Point<Pixels>) {
        self.press = Some(Press { source, origin, dragging: false });
    }

    pub(super) fn take_click(&mut self, source: u64) -> bool {
        self.press.take().is_some_and(|press| press.source == source && !press.dragging)
    }

    fn track(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(press) = &mut self.press else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            self.set_line(None, cx);
            return;
        }
        if !press.dragging && (event.position - press.origin).magnitude() <= 2. {
            return;
        }
        press.dragging = true;
        let source = press.source;
        let line = self
            .workspace
            .upgrade()
            .and_then(|workspace| workspace.read(cx).tab_drop_at(source, event.position))
            .map(|(_, line)| line);
        self.set_line(line, cx);
        cx.stop_propagation();
    }

    fn release(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(press) = self.press.as_ref() else { return };
        if !press.dragging {
            cx.defer_in(window, |this, _, _| this.press = None);
            return;
        }
        let source = press.source;
        self.press = None;
        self.set_line(None, cx);
        let moved = self.workspace.update(cx, |this, cx| {
            if let Some((target, _)) = this.tab_drop_at(source, event.position) {
                this.move_tab(source, target, cx);
                true
            } else {
                false
            }
        });
        if matches!(moved, Ok(true)) {
            request_drop_frame(window, cx);
        }
        cx.stop_propagation();
    }

    fn set_line(&mut self, line: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        if self.line != line {
            self.line = line;
            cx.notify();
        }
    }
}

fn request_drop_frame(_window: &Window, _cx: &App) {
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::Retained;
        use objc2_app_kit::NSView;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if let Ok(handle) = HasWindowHandle::window_handle(_window)
            && let RawWindowHandle::AppKit(handle) = handle.as_raw()
        {
            // The live NSView belongs to this window and mouse dispatch runs on the main thread.
            let view = unsafe { Retained::retain(handle.ns_view.cast::<NSView>().as_ptr()) };
            if let Some(view) = view {
                // AppKit can reenter GPUI to draw: run after mouse dispatch releases its borrow.
                _cx.foreground_executor()
                    .spawn(async move {
                        if view.window().is_some() {
                            view.setNeedsDisplay(true);
                            view.displayIfNeeded();
                        }
                    })
                    .detach();
            }
        }
    }
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = self.line;
        let release = cx.listener(Self::release);
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                if let Some(line) = line {
                    window.paint_quad(fill(line, rgb(LINE_COLOR)));
                }
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() {
                        release(event, window, cx);
                    }
                });
            },
        )
        .absolute()
    }
}

impl Workspace {
    fn tab_drop_at(&self, source: u64, position: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let viewport = self.tab_scroll.bounds();
        if self.busy || !viewport.contains(&position) {
            return None;
        }
        let source = self.tab_position(source)?;
        let offset = self.tab_scroll.offset();
        let (target, tab) = (0..self.tabs.len())
            .filter_map(|index| Some((index, self.tab_scroll.bounds_for_item(index)? + offset)))
            .find(|(_, tab)| tab.contains(&position))?;
        if source == target {
            return None;
        }
        let x = if source < target { tab.right() - LINE_WIDTH } else { tab.left() };
        let line = Bounds::new(point(x, tab.top()), size(LINE_WIDTH, tab.size.height));
        Some((target, line.intersect(&viewport)))
    }
}
