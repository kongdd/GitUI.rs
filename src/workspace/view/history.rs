use chrono::{DateTime, Local};
use gitui_rs::{
    git::{CommitSummary, github::actions::CiStatus},
    ui::history_time,
};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, Window, div, prelude::*, px, rgb};

use gpui_component::{
    Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    menu::ContextMenuExt,
};

use super::{
    HISTORY_ROW_HEIGHT, HOVER, MUTED, PANE_TOP_INSET, Page, SELECTED, Sidebar, Workspace, Worktree,
    change_stats, chip, column, history_graph, history_menu::HistoryMenu, row, scroll,
};
use crate::workspace::history::HistoryTarget;

impl Workspace {
    pub(super) fn history(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let now = Local::now();
        let content = scroll("commits")
            .pt(PANE_TOP_INSET)
            .child(self.history_row(tree, Page::Working, &now, cx))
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
            .when(tree.catalog.commits.is_empty() && tree.catalog.filter.has_hidden(), |list| {
                list.child(
                    super::button("show-hidden", "Show Hidden Branches", !self.busy).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.history_filter(window, cx, |filter| filter.show_all())
                        }),
                    ),
                )
            })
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
    ) -> AnyElement {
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
        let selection = &self.tabs[self.active].commit_selection;
        let selected =
            tree.page == page || matches!(page, Page::Commit(index) if selection.contains(index));
        let is_head = tree.catalog.graph.head.map(Page::Commit) == Some(page);
        let key = match page {
            Page::Working => SharedString::from("working-changes"),
            Page::Commit(index) => SharedString::from(tree.catalog.commits[index].id().to_owned()),
        };
        let ci = self.tabs[self.active]
            .ci
            .get(key.as_ref(), now.timestamp())
            .map(|badge| ci_badge(key.clone(), badge.status, badge.url.clone()));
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
                            .children(ci)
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
        if let Page::Commit(index) = page
            && !self.busy
        {
            let selected = selection.for_menu(index);
            if !tree.repo.is_local() && selected.len() > 1 {
                return row.into_any_element();
            }
            let menu = HistoryMenu {
                workspace: cx.weak_entity(),
                selected,
                target: HistoryTarget {
                    repo: tree.repo.clone(),
                    catalog: tree.catalog.clone(),
                    index,
                },
            };
            row.context_menu(move |popup, window, cx| menu.build(popup, window, cx))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
}

pub(super) fn commit_header(commit: &CommitSummary, tree: &Worktree) -> Div {
    let hash = |value: &str| div().font_family("Menlo").text_size(px(11.)).child(value.to_owned());
    let author = format!("{} <{}>", commit.author, commit.author_email);
    let parents = if commit.parents.is_empty() { "—".into() } else { commit.parents.join("\n") };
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
            change_stats(tree.file_count(), tree.commit_totals(), " changed"),
        ))
        .child(
            column()
                .my_2()
                .p_2()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .line_height(px(20.))
                        .child(commit.subject.clone()),
                )
                .when(!commit.body.is_empty(), |message| {
                    message.child(div().text_size(px(13.)).child(commit.body.clone()))
                }),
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
        author.child(div().flex_shrink_0().italic().child(history_time(commit.authored_at, now)))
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

fn ci_badge(id: SharedString, status: CiStatus, url: String) -> Button {
    let (icon, color, label) = match status {
        CiStatus::Passed => (IconName::CircleCheck, 0x1a7f37, "CI passed"),
        CiStatus::Failed => (IconName::CircleX, 0xcf222e, "CI failed"),
        CiStatus::Pending => (IconName::LoaderCircle, 0x9a6700, "CI queued or running"),
        CiStatus::Skipped => (IconName::Minus, MUTED, "CI skipped or cancelled"),
    };
    Button::new(SharedString::from(format!("ci-checks-{id}")))
        .ghost()
        .compact()
        .size(px(18.))
        .child(Icon::new(icon).with_size(px(14.)).text_color(rgb(color)))
        .accessibility_label(label.to_owned())
        .tooltip(label)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.open_url(&url);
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
