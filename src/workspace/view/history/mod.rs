mod branch_menu;
mod graph;
mod menu;
mod tag_menu;

pub(super) use branch_menu::branch_context_menu;
pub(super) use menu::with_history_request;
pub(super) use tag_menu::tag_context_menu;

use chrono::{DateTime, Local};
use gitui_rs::{
    git::{CommitSummary, github::actions::CiStatus},
    ui::history_time,
};
use gpui::{
    AnyElement, App, Context, Div, FontWeight, SharedString, Stateful, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use gpui_component::{
    Icon, IconName, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    menu::{ContextMenuExt, PopupMenuItem},
};
use gpui_interactions::{SelectableLine, TextNavigation};

use super::{
    HISTORY_ROW_HEIGHT, HOVER, MUTED, PANE_TOP_INSET, PAPER, Page, SELECTED, Sidebar, Workspace,
    Worktree, bind_text, change_stats, chip, column, row, scroll,
};
use crate::workspace::{Tab, ci::CiBadge, history::HistoryTarget};

use menu::HistoryMenu;

impl Workspace {
    pub(super) fn history(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        if self.tab().unwrap().files.visible {
            return self.sidebar(Sidebar::Commits, self.file_list(cx), window, cx);
        }
        let now = Local::now();
        let content = scroll("commits")
            .track_scroll(&self.tab().unwrap().history_scroll)
            .pt(PANE_TOP_INSET)
            .child(self.history_row(tree, None, &now, cx))
            .when_some(tree.catalog.filter.search.as_ref(), |list, search| {
                list.child(
                    row()
                        .gap_1()
                        .p_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(format!("{}: {}", search.branch.name, search.query)),
                        )
                        .child(super::button("clear-search", "Clear", !self.busy).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.history_filter(window, cx, |filter| filter.search = None);
                            }),
                        )),
                )
                .when(tree.catalog.commits.is_empty(), |list| {
                    list.child(super::notice("No matching commits"))
                })
            })
            .when(
                tree.catalog.history_loaded
                    && tree.catalog.commits.is_empty()
                    && tree.catalog.filter.has_hidden(),
                |list| {
                    list.child(
                        super::button("show-hidden", "Show Hidden Branches", !self.busy).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.history_filter(window, cx, |filter| filter.show_all())
                            }),
                        ),
                    )
                },
            )
            .children(
                (0..tree.catalog.commits.len())
                    .map(|index| self.history_row(tree, Some(index), &now, cx)),
            )
            .when(
                !tree.catalog.history_loaded
                    && self.tab().is_some_and(|tab| tab.refresh_error.is_none()),
                |list| list.child(super::notice("Loading commit history…")),
            );
        self.sidebar(Sidebar::Commits, content, window, cx)
    }

    fn history_row(
        &self,
        tree: &Worktree,
        index: Option<usize>,
        now: &DateTime<Local>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let page = index.map_or(Page::Working, Page::Commit);
        let key = match index {
            None => SharedString::from("working-changes"),
            Some(index) => SharedString::from(tree.catalog.commits[index].id().to_owned()),
        };
        let (id, title, metadata, count) = match index {
            None => (
                0,
                if tree.catalog.status_pending && !tree.catalog.status.has_changes() {
                    SharedString::from("Checking working tree…")
                } else {
                    SharedString::from(tree.catalog.pending_stats.title())
                },
                metadata("Commit Changes"),
                None,
            ),
            Some(index) => {
                let commit = &tree.catalog.commits[index];
                let badge = self.tab().unwrap().ci.get(key.as_ref(), now.timestamp());
                let ci = badge.map(|badge| ci_badge(key.clone(), badge, cx));
                (
                    index + 1,
                    commit.subject.clone().into(),
                    commit_metadata(tree, index, now, ci),
                    Some(commit.files.len()),
                )
            }
        };
        let selection = &self.tab().unwrap().commit_selection;
        let selected = tree.page == page || index.is_some_and(|index| selection.contains(index));
        let is_head = tree.catalog.graph.head.map(Page::Commit) == Some(page);
        let row = row()
            .id(key)
            .role(gpui::Role::Button)
            .aria_label(title.clone())
            .aria_selected(selected)
            .h(HISTORY_ROW_HEIGHT)
            .flex_shrink_0()
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(SELECTED)))
            .when(!selected, |row| row.hover(|style| style.bg(rgb(HOVER))))
            .child(graph::row(&tree.catalog.graph, id))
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
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                this.select_history(page, event.modifiers(), window, cx)
            }));
        if let Some(index) = index
            && !self.busy
        {
            let selected = selection.for_menu(index);
            let menu = HistoryMenu {
                workspace: cx.weak_entity(),
                selected,
                target: HistoryTarget {
                    repo: tree.repo.clone(),
                    catalog: tree.catalog.clone(),
                    index,
                },
            };
            let can_sync = self.sync_available();
            row.context_menu(move |popup, window, cx| {
                menu.build_with_tags(popup, window, cx, can_sync)
            })
            .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    pub(super) fn history_header(
        &self,
        tab: &Tab,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Div {
        let tree = &tab.tree;
        let commits = &tree.catalog.commits;
        let stats = if matches!(tree.page, Page::Compare { .. }) && tab.commit_files_job.is_some() {
            div().child("Comparing…")
        } else {
            change_stats(
                tree.file_count(),
                self.settings.total_lines(tree.commit_files.iter()),
                " changed",
            )
        };
        match tree.page {
            Page::Commit(i) => commit_header(&commits[i], commits.len() > 1, stats, window, cx),
            Page::Compare { base, head } => {
                comparison_header(&commits[base], &commits[head], stats)
            }
            Page::Working => unreachable!("working changes have no history header"),
        }
    }
}

fn comparison_header(base: &CommitSummary, head: &CommitSummary, stats: Div) -> Div {
    let revision = |commit: &CommitSummary| {
        div().truncate().child(format!("{}  {}", &commit.id()[..8], commit.subject))
    };
    column()
        .px_3()
        .py_2()
        .text_size(px(12.))
        .line_height(px(19.))
        .child(commit_field("From", revision(base)))
        .child(commit_field("To", revision(head)))
        .child(commit_field("Net changes", stats))
}

fn commit_header(
    commit: &CommitSummary,
    can_compare: bool,
    stats: Div,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let hash = |value: &str| div().font_family("Menlo").text_size(px(11.)).child(value.to_owned());
    let author = format!("{} <{}>", commit.author, commit.author_email);
    let parents = if commit.parents.is_empty() { "—".into() } else { commit.parents.join("\n") };
    let hint = if cfg!(target_os = "macos") {
        "⌘-click another commit to compare"
    } else {
        "Ctrl-click another commit to compare"
    };
    column()
        .px_3()
        .pt_2()
        .text_size(px(12.))
        .line_height(px(19.))
        .child(commit_field("Commit Hash", hash(commit.id())))
        .child(commit_field("Tree", hash(&commit.tree_id)))
        .child(commit_field("Author", div().text_ellipsis().child(author)))
        .child(commit_field("Date", commit.authored_at.format("%Y-%m-%d %H:%M:%S%:z").to_string()))
        .child(commit_field(
            if commit.parents.len() > 1 { "Parents" } else { "Parent" },
            hash(&parents),
        ))
        .child(commit_field(
            "Stats",
            stats.when(can_compare, |stats| {
                stats.child(div().truncate().text_color(rgb(MUTED)).child(hint))
            }),
        ))
        .child(commit_message(commit, window, cx))
}

fn commit_message(commit: &CommitSummary, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let id = SharedString::from(commit.id().to_owned());
    let navigation = TextNavigation::new(id.clone(), 0, None, window, cx);
    let line =
        |order, text: &str| SelectableLine::new(navigation.clone(), 0, order, text.to_owned());
    bind_text(column().id(id), &navigation)
        .cursor_text()
        .my_2()
        .p_2()
        .gap_1()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .line_height(px(20.))
                .child(line(0, &commit.subject)),
        )
        .when(!commit.body.is_empty(), |message| {
            let body = commit.body.split('\n').enumerate();
            message.child(
                column()
                    .text_size(px(13.))
                    .children(body.map(|(index, text)| line(index as u64 + 1, text))),
            )
        })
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

fn commit_metadata(
    tree: &Worktree,
    index: usize,
    now: &DateTime<Local>,
    ci: Option<AnyElement>,
) -> Div {
    let commit = &tree.catalog.commits[index];
    let mut refs = tree.catalog.commit_refs(index).peekable();
    let details = metadata(&commit.author).children(ci);
    if refs.peek().is_none() {
        details.child(div().flex_shrink_0().italic().child(history_time(commit.authored_at, now)))
    } else {
        let color = rgb(graph::color(tree.catalog.graph.rows[index + 1].node));
        details.children(refs.take(2).map(|(group, reference)| {
            let label = chip(reference.name.clone())
                .min_w_0()
                .flex_shrink_1()
                .truncate()
                .text_size(px(12.));
            match group.title {
                "Branches" => {
                    label.bg(rgb(PAPER).blend(color.opacity(0.52))).text_color(rgb(0x334654))
                }
                "Remotes" => label.border_l_4().border_color(color).text_color(rgb(0x505050)),
                _ => label.bg(rgb(0xffd33f)).text_color(rgb(0x795600)),
            }
        }))
    }
}

fn ci_badge(id: SharedString, badge: &CiBadge, cx: &Context<Workspace>) -> AnyElement {
    let summary = badge.summary;
    let (icon, color, label) = match summary.status {
        CiStatus::Passed => (IconName::Check, 0x1a7f37, "CI passed"),
        CiStatus::Failed => (IconName::Close, 0xb4232d, "CI failed"),
        CiStatus::Pending => (IconName::LoaderCircle, 0x805600, "CI queued or running"),
        CiStatus::Skipped => (IconName::Minus, MUTED, "CI skipped or cancelled"),
    };
    let style = ButtonCustomVariant::new(cx)
        .foreground(rgb(color).into())
        .hover(rgb(0xe6eaee).into())
        .active(rgb(0xd8dee4).into());
    let (passed, total) = (summary.passed, summary.total);
    let url = badge.url.clone();
    Button::new(SharedString::from(format!("ci-checks-{id}")))
        .custom(style)
        .cursor_pointer()
        .rounded(px(5.))
        .h(px(20.))
        .with_size(px(20.))
        .child(
            row()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(format!("{passed}/{total}")),
                )
                .child(Icon::new(icon).with_size(px(14.))),
        )
        .accessibility_label(format!("{label}: {passed} of {total} checks passed"))
        .when(summary.status != CiStatus::Passed, |button| button.tooltip(label))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.open_url(&url);
        })
        .context_menu({
            let workspace = cx.weak_entity();
            move |menu, _, _| {
                let id = id.clone();
                let workspace = workspace.clone();
                menu.min_w(px(0.)).item(PopupMenuItem::new("Refresh").on_click(move |_, _, cx| {
                    let _ = workspace.update(cx, |this, _| this.refresh_ci_commit(id.as_ref()));
                }))
            }
        })
        .into_any_element()
}

fn defer_menu_action(
    item: PopupMenuItem,
    workspace: WeakEntity<Workspace>,
    run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + Clone + 'static,
) -> PopupMenuItem {
    item.on_click(move |_, window, cx| {
        let (workspace, run) = (workspace.clone(), run.clone());
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |this, cx| run(this, window, cx));
        });
    })
}

fn metadata(label: &str) -> Div {
    row()
        .gap_1()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(0x707070))
        .child(div().flex_1().min_w_0().italic().truncate().child(label.to_owned()))
}
