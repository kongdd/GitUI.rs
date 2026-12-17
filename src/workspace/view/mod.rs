mod ai;
mod apps;
mod changes;
mod chrome;
mod diff;
mod errors;
mod file_list;
mod files;
mod history;
mod icons;
mod push_menu;
mod review_menu;
mod sidebar;
mod summary;
mod tab_drag;

pub(super) use chrome::WorkspaceHeader;
pub(super) use file_list::FileList;
pub(crate) use push_menu::init as init_push_menu;
pub(super) use summary::Summary;
pub(super) use tab_drag::TabDrag;
pub use tab_drag::WorkspaceWindow;

use std::{rc::Rc, sync::Arc};

use gitui_rs::git::LineStats;
use gitui_rs::ui::{ChangeSelection, FileDirection, Sidebar};
use gpui::{
    Context, Div, ElementId, Image, ImageFormat, MouseButton, Pixels, SharedString, Stateful, Svg,
    Window, div, prelude::*, px, rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
};

use gpui_interactions::{TextMotion, TextNavigation, copy_selection};

use super::{Page, Update, Workspace, Worktree};
use crate::{NextFile, PreviousFile};

const PAPER: u32 = 0xf9fafb;
const UNTRACKED: u32 = 0xdde1e4;
const BORDER: u32 = 0xc9d0d6;
const SELECTED: u32 = 0xc8dff1;
const HOVER: u32 = 0xe0ebf3;
const INK: u32 = 0x222c34;
const MUTED: u32 = 0x54616b;
const PANE_HEADER_HEIGHT: f32 = 28.;
const PANE_TOP_INSET: Pixels = px(4.);
const HISTORY_ROW_HEIGHT: Pixels = px(48.);
const CHIP_FONT_SIZE: Pixels = px(11.);
const CHIP_PADDING: Pixels = px(4.);

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let count_svg_lines = self.settings.count_svg_lines;
        let row_height = px(self.settings.file_row_height());
        if let Some(tab) = self.tab_mut() {
            tab.files.sync(&tab.tree, count_svg_lines, row_height);
        }
        column()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .when(self.error_panel.is_some(), |root| {
                root.capture_key_down(cx.listener(
                    |this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            this.show_error_panel(None, window, cx);
                            cx.stop_propagation();
                        }
                    },
                ))
            })
            .key_context("GitUI")
            .on_action(copy_selection)
            .capture_any_mouse_up(cx.listener(Self::finish_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_resize))
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| {
                this.step_file(FileDirection::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextFile, window, cx| {
                this.step_file(FileDirection::Next, window, cx)
            }))
            .when_some(self.tree(), |root, tree| root.child(self.toolbar(tree, window, cx)))
            .children(
                self.error
                    .iter()
                    .chain(self.tab().and_then(|tab| tab.refresh_error.as_ref()))
                    .map(|error| div().p_2().bg(rgb(0xfae6e8)).child(error.clone())),
            )
            .when_some(self.tab().and_then(|tab| tab.ci.issue()), |root, issue| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .bg(rgb(0xfae6e8))
                        .child(div().flex_1().child(issue.message.clone()))
                        .when(issue.desktop, |row| {
                            row.child(button("ci-desktop", "Request Mac Access…", true).on_click(
                                cx.listener(|this, _, _, cx| this.request_ci_desktop(cx)),
                            ))
                        }),
                )
            })
            .child(match self.tree() {
                Some(tree) => div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.settings.show_locations, |body| {
                        body.child(self.locations(tree, window, cx))
                    })
                    .child(self.history(tree, window, cx))
                    .child(self.detail(tree, window, cx))
                    .child(self.sidebar_handles(window, cx)),
                None => div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_color(rgb(MUTED))
                    .child(if self.busy { "Opening repository…" } else { "No repository open" })
                    .when(!self.busy, |empty| {
                        empty.child(
                            button("open-empty", "Open Repository…", true).primary().on_click(
                                cx.listener(|this, _, window, cx| this.choose(window, cx)),
                            ),
                        )
                    }),
            })
            .children(self.error_overlay(window, cx))
    }
}

impl Workspace {
    fn locations_width(&self, viewport: f32) -> f32 {
        if self.settings.show_locations {
            self.sidebar_width(Sidebar::Locations, viewport)
        } else {
            0.
        }
    }

    pub(super) fn compact_detail(&self, window: &Window) -> bool {
        let viewport = window.viewport_size().width.into();
        let locations = self.locations_width(viewport);
        viewport - locations - self.sidebar_width(Sidebar::Commits, viewport) < 520.
    }

    fn detail(&self, tree: &Worktree, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let compact = self.compact_detail(window);
        column().flex_1().min_w_0().min_h_0().child(self.detail_tabs(tree, cx)).child(
            match tree.detail_file {
                Some(index) => self.focused_file(tree, index, window, cx).into_any_element(),
                None => column()
                    .flex_1()
                    .min_h_0()
                    .when(tree.page == Page::Working, |detail| {
                        detail.child(self.composer(tree, cx))
                    })
                    .child(self.summary(compact, window, cx))
                    .into_any_element(),
            },
        )
    }
}

fn disclosure(expanded: bool, color: u32) -> Svg {
    const DOWN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 2h8L5 8Z"/></svg>"#;
    const RIGHT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4Z"/></svg>"#;
    let icon = if expanded { DOWN } else { RIGHT };
    svg().data(icon.as_bytes()).size(px(10.)).flex_shrink_0().text_color(rgb(color))
}

fn change_stats(files: usize, lines: Option<LineStats>, suffix: &str) -> Div {
    let unit = if files == 1 { "file" } else { "files" };
    row().gap_2().child(format!("{files} {unit}{suffix}")).children(lines.map(line_counts))
}

fn line_counts(stats: LineStats) -> Div {
    let (removed, added) = line_count_chips(stats);
    row().gap_1().flex_shrink_0().child(removed).child(added)
}

fn line_count_labels(stats: LineStats) -> [SharedString; 2] {
    [format!("−{}", stats.deletions).into(), format!("+{}", stats.additions).into()]
}

fn line_count_chips(stats: LineStats) -> (Div, Div) {
    let [removed, added] = line_count_labels(stats);
    let text_color = rgb(0x404040);
    (
        chip(removed).bg(rgb(0xedbebe)).text_color(text_color),
        chip(added).bg(rgb(0xbce4bc)).text_color(text_color),
    )
}

fn chip(label: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(CHIP_PADDING)
        .rounded(px(3.))
        .bg(rgb(0xdde3e8))
        .text_color(rgb(MUTED))
        .text_size(CHIP_FONT_SIZE)
        .line_height(px(16.))
        .child(label.into())
}

fn bind_text(view: Stateful<Div>, navigation: &Rc<TextNavigation>) -> Stateful<Div> {
    navigation
        .bind(view)
        .on_action(navigation.on_motion::<PreviousFile>(TextMotion::Left))
        .on_action(navigation.on_motion::<NextFile>(TextMotion::Right))
}

fn scroll(id: impl Into<ElementId>) -> Stateful<Div> {
    column().id(id).flex_1().min_h_0().overflow_y_scroll()
}

fn button(id: &'static str, label: impl Into<SharedString>, enabled: bool) -> Button {
    Button::new(id).small().rounded(px(4.)).label(label).disabled(!enabled)
}

fn band(height: f32, background: u32) -> Div {
    row()
        .h(px(height))
        .flex_shrink_0()
        .px_3()
        .bg(rgb(background))
        .border_b_1()
        .border_color(rgb(BORDER))
}

fn notice(message: impl Into<gpui::SharedString>) -> Div {
    div().p_3().text_color(rgb(MUTED)).child(message.into())
}

fn svg_image(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
}

fn row() -> Div {
    div().flex().items_center()
}

fn column() -> Div {
    div().flex().flex_col()
}
