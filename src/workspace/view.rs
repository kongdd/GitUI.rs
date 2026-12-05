use std::path::Path;

mod chrome;
mod diff;
mod summary;

pub(super) use summary::Summary;

use gitui_rs::chrome::FileDirection;
use gitui_rs::git::{Area, Change, CommitState, CommitSummary, IndexAction, LineStats};
use gitui_rs::patch::Preview;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, SharedString, Stateful, Svg, Window, div,
    prelude::*, px, relative, rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::Textarea,
    tooltip::Tooltip,
};

use super::{Page, Update, Workspace, Worktree, repo_name};
use crate::{CloseRepository, NextFile, OpenRepository, PreviousFile, Refresh};

const PAPER: u32 = 0xf9fafb;
const PANEL: u32 = 0xeceff1;
const SIDEBAR: u32 = 0xe2e6e8;
const BORDER: u32 = 0xc9d0d6;
const SELECTED: u32 = 0xc8dff1;
const HOVER: u32 = 0xe0ebf3;
const ACCENT: u32 = 0x167dc2;
const INK: u32 = 0x222c34;
const MUTED: u32 = 0x54616b;
const PANE_HEADER_HEIGHT: f32 = 32.;
const EXPAND_CONTROL_HEIGHT: f32 = 29.;

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        column()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .key_context("GitUI")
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
                    .when(self.show_locations, |body| {
                        body.child(self.locations(tree, cx))
                    })
                    .child(self.history(tree, cx))
                    .child(self.detail(tree, cx)),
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
    fn history(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        sidebar(324., PANEL, "Commits").max_w(relative(0.33)).child(
            scroll("commits")
                .child(self.history_row(tree, Page::Working, cx))
                .children(
                    (0..tree.catalog.commits.len())
                        .map(|index| self.history_row(tree, Page::Commit(index), cx)),
                ),
        )
    }

    fn history_row(&self, tree: &Worktree, page: Page, cx: &Context<Self>) -> Stateful<Div> {
        let (id, title, metadata, count) = match page {
            Page::Working => {
                let count = tree.catalog.status.changes.len();
                let title = match count {
                    0 => "No changes".into(),
                    1 => "1 pending change".into(),
                    _ => format!("{count} pending changes"),
                };
                (
                    0,
                    SharedString::from(title),
                    metadata("Working Directory"),
                    None,
                )
            }
            Page::Commit(index) => {
                let commit = &tree.catalog.commits[index];
                let mut refs = tree.catalog.commit_refs(index).peekable();
                let meta = if refs.peek().is_none() {
                    metadata(&commit.author).child(div().flex_shrink_0().child(commit.time.clone()))
                } else {
                    metadata(&commit.author).children(refs.take(2).map(|(group, reference)| {
                        chip(reference.name.clone())
                            .max_w(px(100.))
                            .text_ellipsis()
                            .when(group.title == "Branches", |chip| {
                                chip.bg(rgb(0x1177b7)).text_color(rgb(0xffffff))
                            })
                    }))
                };
                (
                    index + 1,
                    commit.subject.clone().into(),
                    meta,
                    Some(commit.files.len()),
                )
            }
        };
        let selected = tree.page == page;
        row()
            .id(("commit", id))
            .role(gpui::Role::Button)
            .aria_label(title.clone())
            .h(px(48.))
            .flex_shrink_0()
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(SELECTED)))
            .when(!selected, |row| row.hover(|style| style.bg(rgb(HOVER))))
            .child(timeline_dot(page))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .pr_3()
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .when(selected || page == Page::Commit(0), |text| {
                                        text.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .child(title),
                            )
                            .when_some(count, |header, count| {
                                header.child(chip(count.to_string()))
                            }),
                    )
                    .child(metadata),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(page, window, cx)))
    }

    fn detail(&self, tree: &Worktree, cx: &mut Context<Self>) -> Div {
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
                    .child(self.summary(cx))
                    .into_any_element(),
            })
    }

    fn focused_file(&self, tree: &Worktree, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let (file, change) = tree.file(index);
        scroll(("focused-file", index))
            .child(
                row()
                    .h(px(38.))
                    .px_3()
                    .gap_2()
                    .bg(rgb(0xd8e9f5))
                    .child(div().flex_1().min_w_0().child(file_path(&file.path)))
                    .when_some(file.stats, |row, stats| row.child(line_counts(stats)))
                    .children(self.index_button(change, cx)),
            )
            .children(self.patch_preview(tree, index, cx))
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
        let (file, change) = tree.file(index);
        let path = &file.path;
        let expanded = tree.previews.is_expanded(index);
        column()
            .id(("file", index))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .id("file-header")
                    .h(px(32.))
                    .flex_shrink_0()
                    .px_2()
                    .bg(rgb(if expanded { 0xb8d7ee } else { 0xd8e9f5 }))
                    .when(!expanded, |row| row.hover(|style| style.bg(rgb(HOVER))))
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
                            .child(disclosure(expanded, 0x758da0))
                            .map(|label| {
                                if file.code == 'D' {
                                    label.child(trash_icon())
                                } else {
                                    label.when(change.is_some(), |label| {
                                        label.child(
                                            chip(file.code.to_string())
                                                .w(px(17.))
                                                .text_center()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0x245f87))
                                                .bg(rgb(0xc8dfef)),
                                        )
                                    })
                                }
                            })
                            .child(file_path(path))
                            .when_some(file.stats, |label, stats| label.child(line_counts(stats)))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.select_file(index, cx)),
                            ),
                    )
                    .children(self.index_button(change, cx)),
            )
            .children(self.patch_preview(tree, index, cx))
    }

    fn patch_preview(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(match tree.previews.get(index)? {
            Preview::Loading => {
                self.request_preview(index, cx);
                notice("Loading diff…").into_any_element()
            }
            Preview::Ready(Ok(patch)) if !patch.is_empty() => diff::view(patch).into_any_element(),
            Preview::Ready(Ok(_)) => notice("No textual changes").into_any_element(),
            Preview::Ready(Err(error)) => notice(error.to_string()).into_any_element(),
        })
    }

    fn index_button(&self, change: Option<&Change>, cx: &Context<Self>) -> Option<Button> {
        let change = change?;
        let label = match change.action()? {
            IndexAction::Stage => "Stage",
            IndexAction::Unstage => "Unstage",
        };
        let change = change.clone();
        Some(
            button("index", label, !self.busy)
                .secondary()
                .w(px(72.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.update(Update::Index(change.clone()), window, cx)
                })),
        )
    }

    fn composer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        column()
            .w_full()
            .flex_shrink_0()
            .px_3()
            .py(px(5.))
            .gap_1()
            .bg(rgb(PAPER))
            .when(!tree.catalog.status.changes.is_empty(), |composer| {
                composer.border_b_1().border_color(rgb(BORDER))
            })
            .child(
                Textarea::new(&self.tabs[self.active].message)
                    .aria_label("Commit message")
                    .appearance(false)
                    .bordered(false)
                    .small()
                    .w_full()
                    .px_0()
                    .font_family("Menlo")
                    .disabled(self.busy),
            )
            .child(self.composer_footer(tree, cx))
    }

    fn composer_footer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        let status = &tree.catalog.status;
        let state = status.commit_state();
        let label = match state {
            CommitState::Empty if status.changes.is_empty() => "Nothing to commit",
            CommitState::Empty => "Nothing staged",
            CommitState::Conflicted => "Resolve conflicts",
            CommitState::Ready => "Commit",
        };
        let enabled = state == CommitState::Ready
            && !self.busy
            && !self.tabs[self.active]
                .message
                .read(cx)
                .value()
                .trim()
                .is_empty();
        let staged = status
            .changes
            .iter()
            .filter(|change| change.area == Area::Staged)
            .count();
        row()
            .w_full()
            .gap_2()
            .h(px(27.))
            .child(author_label(tree.catalog.author.as_deref()))
            .when(staged > 0, |footer| {
                footer.child(chip(format!("{staged} staged")))
            })
            .child(
                button("commit", label, enabled)
                    .flex_shrink_0()
                    .w(relative(0.27))
                    .min_w(px(132.))
                    .max_w(px(224.))
                    .h(px(27.))
                    .rounded(px(2.))
                    .map(|button| {
                        if enabled {
                            button.primary()
                        } else {
                            button
                                .secondary()
                                .bg(rgb(0xcbd2d7))
                                .text_color(rgb(0x4d575f))
                                .border_color(rgb(0xcbd2d7))
                        }
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(tab) = this.tab() {
                            let message = tab.message.read(cx).value();
                            this.update(Update::Commit(message), window, cx);
                        }
                    })),
            )
    }
}

impl Workspace {
    fn locations(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        sidebar(158., SIDEBAR, "Locations").child(scroll("refs").pt_1().children(
            tree.catalog.locations.iter().map(|group| {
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
            }),
        ))
    }
}

fn author_label(author: Option<&str>) -> Stateful<Div> {
    let author = SharedString::from(author.unwrap_or("Git author unavailable").to_owned());
    div()
        .id("commit-author")
        .flex_1()
        .min_w_0()
        .text_ellipsis()
        .text_color(rgb(MUTED))
        .child(author.clone())
        .tooltip(move |window, cx| Tooltip::new(author.clone()).build(window, cx))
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
        .child(commit_field("Date", commit.date.replace('T', " ")))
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
            row()
                .gap_2()
                .child(format!("{} files changed", tree.file_count()))
                .child(line_counts(tree.commit_totals())),
        ))
        .child(
            div()
                .pt_3()
                .pb_2()
                .px_1()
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

fn metadata(label: &str) -> Div {
    row()
        .gap_1()
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(MUTED))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .italic()
                .text_ellipsis()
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

fn line_counts(stats: LineStats) -> Div {
    row()
        .gap_1()
        .flex_shrink_0()
        .child(
            chip(format!("−{}", stats.deletions))
                .bg(rgb(0xf3cfcb))
                .text_color(rgb(0x793832)),
        )
        .child(
            chip(format!("+{}", stats.additions))
                .bg(rgb(0xcce9cd))
                .text_color(rgb(0x2e6035)),
        )
}

fn timeline_dot(page: Page) -> Div {
    let working = page == Page::Working;
    div()
        .h_full()
        .w(px(26.))
        .flex_shrink_0()
        .relative()
        .child(
            div()
                .absolute()
                .top(px(if working { 24. } else { 0. }))
                .bottom_0()
                .left(px(12.))
                .w(px(1.))
                .bg(rgb(0x7aabd0)),
        )
        .child(
            div()
                .absolute()
                .top(px(20.))
                .left(px(9.))
                .size(px(8.))
                .rounded(px(2.))
                .border_1()
                .border_color(rgb(ACCENT))
                .bg(rgb(if working { PAPER } else { ACCENT })),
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

fn sidebar(width: f32, background: u32, title: &'static str) -> Div {
    column()
        .w(px(width))
        .flex_shrink_0()
        .bg(rgb(background))
        .border_r_1()
        .border_color(rgb(BORDER))
        .child(pane_header(title, background))
}

fn pane_header(title: &'static str, background: u32) -> Div {
    band(PANE_HEADER_HEIGHT, background)
        .justify_center()
        .font_weight(FontWeight::MEDIUM)
        .child(title)
}

fn scroll(id: impl Into<ElementId>) -> Stateful<Div> {
    column().id(id).flex_1().min_h_0().overflow_y_scroll()
}

fn button(id: &'static str, label: &'static str, enabled: bool) -> Button {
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
