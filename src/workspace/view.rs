use std::path::Path;

mod changes;
mod chrome;
mod diff;
mod history_graph;
mod summary;

pub(super) use summary::Summary;

use chrono::{DateTime, Local};
use gitui_rs::chrome::{ChangeSelection, FileDirection, Sidebar, history_time};
use gitui_rs::git::{Area, CommitSummary, LineStats};
use gitui_rs::patch::Preview;
use gpui::{
    AnyElement, Axis, Context, Div, DragMoveEvent, ElementId, FontWeight, MouseButton,
    MouseUpEvent, SharedString, Stateful, Svg, Window, div, prelude::*, px, rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    resizable::{HandleEdge, resize_handle},
};

use super::{Page, Update, Workspace, Worktree, repo_name};
use crate::{CloseRepository, NextFile, OpenRepository, PreviousFile, Refresh};

const PAPER: u32 = 0xf9fafb;
const UNTRACKED: u32 = 0xdde1e4;
const PANEL: u32 = 0xeceff1;
const SIDEBAR: u32 = 0xe2e6e8;
const BORDER: u32 = 0xc9d0d6;
const SELECTED: u32 = 0xc8dff1;
const HOVER: u32 = 0xe0ebf3;
const INK: u32 = 0x222c34;
const MUTED: u32 = 0x54616b;
const PANE_HEADER_HEIGHT: f32 = 32.;
const EXPAND_CONTROL_HEIGHT: f32 = 29.;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        column()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .key_context("GitUI")
            .capture_any_mouse_up(cx.listener(Self::finish_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_resize))
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| {
                this.step_file(FileDirection::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextFile, window, cx| {
                this.step_file(FileDirection::Next, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenRepository, window, cx| this.choose(window, cx)))
            .on_action(
                cx.listener(|this, _: &Refresh, window, cx| {
                    this.update(Update::Refresh, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CloseRepository, window, cx| {
                this.close_tab(this.active, window, cx);
            }))
            .child(self.titlebar())
            .child(self.repo_tabs(cx))
            .when_some(self.tree(), |root, tree| root.child(self.toolbar(tree, cx)))
            .when_some(self.error.as_ref(), |root, error| {
                root.child(div().p_2().bg(rgb(0xfae6e8)).child(error.clone()))
            })
            .child(match self.tree() {
                Some(tree) => div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.settings.show_locations, |body| {
                        body.child(self.locations(tree, window, cx))
                    })
                    .child(self.history(tree, window, cx))
                    .child(self.detail(tree, window, cx)),
                None => div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_color(rgb(MUTED))
                    .child(if self.busy {
                        "Opening repository…"
                    } else {
                        "No repository open"
                    })
                    .when(!self.busy, |empty| {
                        empty.child(
                            button("open-empty", "Open Repository…", true)
                                .primary()
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.choose(window, cx)),
                                ),
                        )
                    }),
            })
    }
}

impl Workspace {
    fn history(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let now = Local::now();
        let content = scroll("commits")
            .child(self.history_row(tree, Page::Working, &now, cx))
            .children(
                (0..tree.catalog.commits.len())
                    .map(|index| self.history_row(tree, Page::Commit(index), &now, cx)),
            );
        self.sidebar(Sidebar::Commits, content, window, cx)
    }

    fn history_row(
        &self,
        tree: &Worktree,
        page: Page,
        now: &DateTime<Local>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (id, title, metadata, count) = match page {
            Page::Working => (
                0,
                SharedString::from(tree.catalog.pending_stats.title()),
                metadata("Commit Changes"),
                None,
            ),
            Page::Commit(index) => {
                let commit = &tree.catalog.commits[index];
                (
                    index + 1,
                    commit.subject.clone().into(),
                    commit_metadata(tree, index, now),
                    Some(commit.files.len()),
                )
            }
        };
        let selected = tree.page == page;
        let is_head = tree.catalog.graph.head.map(Page::Commit) == Some(page);
        row()
            .id(("commit", id))
            .role(gpui::Role::Button)
            .aria_label(title.clone())
            .h(px(48.))
            .flex_shrink_0()
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(SELECTED)))
            .when(!selected, |row| row.hover(|style| style.bg(rgb(HOVER))))
            .child(history_graph::row(&tree.catalog.graph, id))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .pr_1()
                    .child(
                        row()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(0x141414))
                                    .when(is_head, |text| text.font_weight(FontWeight::BOLD))
                                    .child(title),
                            )
                            .when_some(count, |header, count| {
                                header.child(
                                    chip(count.to_string())
                                        .bg(rgb(0xcccdcf))
                                        .text_color(rgb(0x141414))
                                        .text_size(px(12.)),
                                )
                            }),
                    )
                    .child(metadata),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(page, window, cx)))
    }

    fn detail(&self, tree: &Worktree, window: &Window, cx: &mut Context<Self>) -> Div {
        let viewport = window.viewport_size().width.into();
        let locations = if self.settings.show_locations {
            self.sidebar_width(Sidebar::Locations, viewport)
        } else {
            0.
        };
        let compact = viewport - locations - self.sidebar_width(Sidebar::Commits, viewport) < 520.;
        column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.detail_tabs(tree, cx))
            .child(match tree.detail_file {
                Some(index) => self.focused_file(tree, index, cx).into_any_element(),
                None => column()
                    .flex_1()
                    .min_h_0()
                    .when(tree.page == Page::Working, |detail| {
                        detail.child(self.composer(tree, cx))
                    })
                    .child(self.summary(compact, cx))
                    .into_any_element(),
            })
    }

    fn focused_file(&self, tree: &Worktree, index: usize, cx: &mut Context<Self>) -> Div {
        let (file, _) = tree.file(index);
        column()
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .bg(rgb(0xd8e9f5))
                    .child(div().flex_1().min_w_0().child(file_path(&file.path)))
                    .when_some(file.stats, |row, stats| row.child(line_counts(stats)))
                    .children(self.change_actions(ChangeSelection::File(index), cx)),
            )
            .child(scroll(("focused-file", index)).children(self.patch_preview(tree, index, cx)))
    }

    fn expand_control(&self, tree: &Worktree, cx: &Context<Self>) -> Stateful<Div> {
        let expanded = tree.previews.all_expanded(tree.file_count());
        let label = if expanded {
            "Collapse all"
        } else {
            "Expand all"
        };
        row()
            .id("expand-all")
            .h(px(EXPAND_CONTROL_HEIGHT))
            .px_5()
            .gap_2()
            .bg(rgb(PAPER))
            .block_mouse_except_scroll()
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_expanded(expanded)
            .cursor_pointer()
            .hover(|style| style.bg(rgb(HOVER)))
            .child(disclosure(expanded, 0x7d8082))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_all_files(cx)))
    }

    fn file(&self, tree: &Worktree, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        column()
            .id(("file", index))
            .child(self.file_header(tree, index, None, cx))
            .children(self.patch_preview(tree, index, cx))
    }

    fn file_header(
        &self,
        tree: &Worktree,
        index: usize,
        pin: Option<gpui::Pixels>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (file, change) = tree.file(index);
        let path = &file.path;
        let expanded = tree.previews.is_expanded(index);
        let working = change.is_some();
        let area = change.map(|change| change.area);
        let untracked = area == Some(Area::Untracked);
        let background = match (area, expanded) {
            (Some(Area::Untracked | Area::Working), _) => UNTRACKED,
            (_, true) => 0xa7cce7,
            (_, false) => 0xb2d3ea,
        };
        row()
            .id(("file-header", index))
            .h(px(file_header_height(working)))
            .border_t_1()
            .border_color(rgb(PAPER))
            .block_mouse_except_scroll()
            .flex_shrink_0()
            .px(if working { px(4.) } else { px(8.) })
            .bg(rgb(background))
            .gap_2()
            .child(
                row()
                    .id("show-diff")
                    .role(gpui::Role::Button)
                    .aria_label(if file.code == 'D' {
                        format!("Deleted: {}", path.display())
                    } else {
                        path.to_string_lossy().into_owned()
                    })
                    .aria_expanded(expanded)
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .cursor_pointer()
                    .when(untracked, |label| label.pl_4())
                    .child(disclosure(expanded, 0x758da0))
                    .map(|label| {
                        if file.code == 'D' {
                            label.child(trash_icon())
                        } else {
                            label.when(change.is_some(), |label| {
                                label.child(
                                    div()
                                        .w(px(17.))
                                        .flex_shrink_0()
                                        .text_center()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x507dab))
                                        .child(file.code.to_string()),
                                )
                            })
                        }
                    })
                    .child(if working {
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .child(path.to_string_lossy().into_owned())
                    } else {
                        file_path(path)
                    })
                    .when_some(file.stats, |label, stats| label.child(line_counts(stats)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_file(index, pin, cx))),
            )
            .children(self.change_actions(ChangeSelection::File(index), cx))
    }

    fn patch_preview(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let preview = tree.previews.get(index)?;
        self.request_preview(index, cx);
        Some(match preview {
            Preview::Loading => notice("Loading diff…").into_any_element(),
            Preview::Ready(Ok(patch)) if !patch.is_empty() => {
                let split = tree.file(index).1.is_some_and(|change| {
                    self.tabs[self.active].split_diffs.contains(&change.area)
                });
                diff::view(patch, split).into_any_element()
            }
            Preview::Ready(Ok(_)) => notice("No textual changes").into_any_element(),
            Preview::Ready(Err(error)) => notice(error.to_string()).into_any_element(),
        })
    }
}

impl Workspace {
    fn locations(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let content = scroll("refs")
            .pt_1()
            .children(tree.catalog.locations.iter().map(|group| {
                let title = group.title;
                let expanded =
                    self.tabs[self.active].open_groups.contains(title) && !group.refs.is_empty();
                let label = format!("{} ({})", title.to_uppercase(), group.refs.len());
                column()
                    .child(
                        row()
                            .id(title)
                            .h(px(24.))
                            .px_2()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(disclosure(expanded, 0x7d8082))
                            .child(label.clone())
                            .when(!group.refs.is_empty(), |header| {
                                header
                                    .role(gpui::Role::Button)
                                    .aria_label(label)
                                    .aria_expanded(expanded)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(HOVER)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_group(title, cx)
                                    }))
                            }),
                    )
                    .when(expanded, |section| {
                        section.children(group.refs.iter().map(|reference| {
                            let name = &reference.name;
                            div()
                                .mx_2()
                                .pl_4()
                                .py(px(2.))
                                .text_size(px(12.))
                                .text_ellipsis()
                                .when(
                                    title == "Branches" && *name == tree.catalog.status.branch,
                                    |label| label.font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(name.clone())
                        }))
                    })
            }));
        self.sidebar(Sidebar::Locations, content, window, cx)
    }
}

fn commit_header(commit: &CommitSummary, tree: &Worktree) -> Div {
    let hash = |value: &str| {
        div()
            .font_family("Menlo")
            .text_size(px(11.))
            .child(value.to_owned())
    };
    let author = format!("{} <{}>", commit.author, commit.author_email);
    let parents = if commit.parents.is_empty() {
        "—".into()
    } else {
        commit.parents.join("\n")
    };
    column()
        .px_3()
        .pt_2()
        .text_size(px(12.))
        .line_height(px(19.))
        .child(commit_field("Commit Hash", hash(commit.id())))
        .child(commit_field("Tree", hash(&commit.tree_id)))
        .child(commit_field("Author", div().text_ellipsis().child(author)))
        .child(commit_field(
            "Date",
            commit
                .authored_at
                .format("%Y-%m-%d %H:%M:%S%:z")
                .to_string(),
        ))
        .child(commit_field(
            if commit.parents.len() > 1 {
                "Parents"
            } else {
                "Parent"
            },
            hash(&parents),
        ))
        .child(commit_field(
            "Stats",
            change_stats(tree.file_count(), Some(tree.commit_totals()), " changed"),
        ))
        .child(
            div()
                .mt_2()
                .mb_2()
                .p_2()
                .border_1()
                .border_color(rgb(BORDER))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .line_height(px(20.))
                .child(commit.subject.clone()),
        )
}

fn commit_field(label: &'static str, value: impl IntoElement) -> Div {
    div()
        .flex()
        .gap_3()
        .min_w_0()
        .child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .text_right()
                .italic()
                .text_color(rgb(MUTED))
                .child(label),
        )
        .child(div().min_w_0().child(value))
}

fn commit_metadata(tree: &Worktree, index: usize, now: &DateTime<Local>) -> Div {
    let commit = &tree.catalog.commits[index];
    let mut refs = tree.catalog.commit_refs(index).peekable();
    let author = metadata(&commit.author);
    if refs.peek().is_none() {
        author.child(
            div()
                .flex_shrink_0()
                .italic()
                .child(history_time(commit.authored_at, now)),
        )
    } else {
        author.children(refs.take(2).map(|(group, reference)| {
            chip(reference.name.clone())
                .max_w(px(100.))
                .truncate()
                .text_size(px(12.))
                .when(group.title == "Branches", |chip| {
                    chip.bg(rgb(0x009df5)).text_color(rgb(0xffffff))
                })
        }))
    }
}

fn metadata(label: &str) -> Div {
    row()
        .gap_1()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(0x707070))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .italic()
                .truncate()
                .child(label.to_owned()),
        )
}

fn disclosure(expanded: bool, color: u32) -> Svg {
    const DOWN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 2h8L5 8Z"/></svg>"#;
    const RIGHT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4Z"/></svg>"#;
    let icon = if expanded { DOWN } else { RIGHT };
    svg()
        .data(icon.as_bytes())
        .size(px(10.))
        .flex_shrink_0()
        .text_color(rgb(color))
}

fn trash_icon() -> Div {
    column()
        .size(px(17.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(rgb(0xc8dfef))
        .child(div().w(px(5.)).h(px(1.)).bg(rgb(MUTED)))
        .child(div().w(px(10.)).h(px(1.)).bg(rgb(MUTED)))
        .child(
            div()
                .mt(px(1.))
                .w(px(7.))
                .h(px(6.))
                .rounded(px(1.))
                .bg(rgb(MUTED)),
        )
}

fn change_stats(files: usize, lines: Option<LineStats>, suffix: &str) -> Div {
    let unit = if files == 1 { "file" } else { "files" };
    row()
        .gap_2()
        .child(format!("{files} {unit}{suffix}"))
        .children(lines.map(line_counts))
}

fn line_counts(stats: LineStats) -> Div {
    let text_color = rgb(0x404040);
    row()
        .gap_1()
        .flex_shrink_0()
        .child(
            chip(format!("−{}", stats.deletions))
                .bg(rgb(0xedbebe))
                .text_color(text_color),
        )
        .child(
            chip(format!("+{}", stats.additions))
                .bg(rgb(0xbce4bc))
                .text_color(text_color),
        )
}

fn file_path(path: &Path) -> Div {
    row()
        .min_w_0()
        .text_size(px(12.))
        .when_some(
            path.parent().filter(|dir| !dir.as_os_str().is_empty()),
            |row, directory| {
                row.child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .text_color(rgb(MUTED))
                        .child(format!("{}/", directory.display())),
                )
            },
        )
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .font_weight(FontWeight::MEDIUM)
                .child(repo_name(path).into_owned()),
        )
}

fn section(title: &'static str, count: usize) -> Div {
    row()
        .h(px(30.))
        .px_5()
        .gap_2()
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(chip(count.to_string()))
}

fn chip(label: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .px_1()
        .rounded(px(3.))
        .bg(rgb(0xdde3e8))
        .text_color(rgb(MUTED))
        .text_size(px(11.))
        .line_height(px(16.))
        .child(label.into())
}

impl Workspace {
    fn sidebar_width(&self, pane: Sidebar, viewport: f32) -> f32 {
        let preferred = match pane {
            Sidebar::Locations => self.settings.locations_width,
            Sidebar::Commits => self.settings.commits_width,
        };
        pane.fit_width(preferred, viewport)
    }

    fn sidebar(
        &self,
        pane: Sidebar,
        content: impl IntoElement,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (title, background) = match pane {
            Sidebar::Locations => ("Locations", SIDEBAR),
            Sidebar::Commits => ("Commits", PANEL),
        };
        let width = px(self.sidebar_width(pane, window.viewport_size().width.into()));
        column()
            .relative()
            .w(width)
            .flex_shrink_0()
            .bg(rgb(background))
            .child(pane_header(title, background))
            .child(content)
            .child(
                resize_handle(("resize-sidebar", pane as usize), Axis::Horizontal)
                    .inside(HandleEdge::Trailing)
                    .on_drag(pane, |_, _, _, cx| cx.new(|_| SidebarDrag))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<Sidebar>, window, cx| {
                            if *event.drag(cx) != pane {
                                return;
                            }
                            let left = event.bounds.right() - width;
                            let requested = (event.event.position.x - left).into();
                            let next =
                                pane.fit_width(requested, window.viewport_size().width.into());
                            let preferred = match pane {
                                Sidebar::Locations => &mut this.settings.locations_width,
                                Sidebar::Commits => &mut this.settings.commits_width,
                            };
                            if *preferred != next {
                                *preferred = next;
                                this.settings_dirty = true;
                                cx.notify();
                            }
                        },
                    )),
            )
    }

    fn finish_resize(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left {
            self.save_settings(cx);
        }
    }
}

struct SidebarDrag;

impl Render for SidebarDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn pane_header(title: &'static str, background: u32) -> Div {
    band(PANE_HEADER_HEIGHT, background)
        .justify_center()
        .font_weight(FontWeight::MEDIUM)
        .child(title)
}

fn file_header_height(working: bool) -> f32 {
    if working { 36. } else { 33. }
}

fn scroll(id: impl Into<ElementId>) -> Stateful<Div> {
    column().id(id).flex_1().min_h_0().overflow_y_scroll()
}

fn button(id: &'static str, label: impl Into<SharedString>, enabled: bool) -> Button {
    Button::new(id)
        .small()
        .rounded(px(4.))
        .label(label)
        .disabled(!enabled)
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

fn row() -> Div {
    div().flex().items_center()
}

fn column() -> Div {
    div().flex().flex_col()
}
