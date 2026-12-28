use gitui_rs::{
    git::{SyncAction, SyncTargets},
    session::ProjectLocation,
    ui::{display_path, repo_name, repo_tab_name},
};
use gpui::{
    AccessibleAction, Anchor, Context, Div, ElementId, Entity, FontWeight, MouseButton, Role,
    ScrollHandle, SharedString, Stateful, StyleRefinement, Svg, WeakEntity, Window, div,
    prelude::*, px, relative, rgb, svg,
};
use gpui_component::{
    Disableable, Selectable, Sizable, TITLE_BAR_HEIGHT, TitleBar,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};

use super::{
    CHIP_FONT_SIZE, MUTED, PANE_HEADER_HEIGHT, PAPER, Workspace, Worktree, band, column,
    push_menu::PushMenu, row,
};
use crate::{
    NextRepository, PreviousRepository,
    workspace::{ErrorPanel, Page, ProjectTab, Update},
};

const TAB_STRIP: u32 = 0xa8b1b9;
const TAB_HEIGHT: f32 = 32.;
pub(super) const TOOLBAR_HEIGHT: f32 = 39.;
const TOOLBAR: u32 = 0xc4cad0;
pub(super) const CONTROL: u32 = 0xdce1e5;
const CHROME_RULE: u32 = 0xb1bac1;
const BRANCH_WIDTH_RATIO: f32 = 0.42;
const BRANCH_MAX_WIDTH: f32 = 400.;

macro_rules! outline {
    ($path:literal) => {
        concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/></svg>"#)
    };
}

pub(super) use outline;

macro_rules! solid {
    ($path:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d=""#,
            $path,
            r#""/></svg>"#
        )
    };
}

const FOLDER: &str = solid!(
    "M1 4a1.5 1.5 0 0 1 1.5-1.5h3.7L8 4h5.5A1.5 1.5 0 0 1 15 5.5v6A1.5 1.5 0 0 1 13.5 13h-11A1.5 1.5 0 0 1 1 11.5Z"
);
const DOWN: &str = solid!("M6.5 1h3v8H13l-5 6-5-6h3.5Z");
const UP: &str = solid!("M9.5 15h-3V7H3l5-6 5 6H9.5Z");
const CARET: &str = solid!("M4.5 6h7L8 11Z");
const PROMPT: &str = solid!("M5 3.5 7 1.5 13.5 8 7 14.5 5 12.5 9.5 8Z");
const ALERT: &str = solid!("M5 1h3l-.3 9H5.3ZM8.2 13.5a1.7 1.7 0 1 1-3.4 0 1.7 1.7 0 1 1 3.4 0");
const ADD: &str = outline!("M8 3.5v9M3.5 8h9");
const CLOSE: &str = outline!("m4.5 4.5 7 7m0-7-7 7");
const TREE: &str = outline!("M2 2h5v3H2zM4 5v8h4M4 8h4M9 7h5v2H9zM9 12h5v2H9z");
const LIST: &str = outline!("M2 3h1m3 0h8M2 8h1m3 0h8M2 13h1m3 0h8");
const SIDEBAR: &str = outline!("M2 3h12v10H2zM6 3v10");
const REFRESH: &str = outline!("M13 7a5 5 0 1 0-.9 4M13 3.5V7H9.5");
const UNIFIED_DIFF: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="4" rx="1"/><rect x="2" y="9" width="12" height="4" rx="1"/></svg>"#;
const SPLIT_DIFF: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="2" width="5" height="12" rx="1"/><rect x="9" y="2" width="5" height="12" rx="1"/></svg>"#;
const GITHUB: &str = solid!(
    "M8 0a8 8 0 0 0-2.53 15.59c.4.07.55-.17.55-.38l-.01-1.49c-2.23.49-2.7-.95-2.7-.95-.36-.93-.89-1.18-.89-1.18-.73-.5.06-.49.06-.49.8.06 1.22.82 1.22.82.72 1.22 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.65-.89-3.65-3.96 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.22 2.2.82a7.65 7.65 0 0 1 4.01 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.28.82 2.15 0 3.08-1.88 3.75-3.67 3.95.29.25.54.73.54 1.48l-.01 2.23c0 .21.14.46.55.38A8 8 0 0 0 8 0Z"
);
#[cfg(target_os = "macos")]
const HERDR: &str = include_str!("../../../assets/icons/herdr.svg");
const BRANCH: &str = outline!(
    "M4 6v4m2.5-1c3 0 5.5-1.5 5.5-4M6 4a2 2 0 1 1-4 0 2 2 0 0 1 4 0m0 8a2 2 0 1 1-4 0 2 2 0 0 1 4 0m8-9a2 2 0 1 1-4 0 2 2 0 0 1 4 0"
);

pub(in crate::workspace) struct WorkspaceHeader(WeakEntity<Workspace>);

impl WorkspaceHeader {
    pub(in crate::workspace) fn new(
        owner: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(owner, |_, _, cx| cx.notify()).detach();
        let mut width = window.viewport_size().width;
        cx.observe_window_bounds(window, move |header, window, cx| {
            let new_width = window.viewport_size().width;
            if new_width < std::mem::replace(&mut width, new_width)
                && let Some(owner) = header.0.upgrade()
            {
                let workspace = owner.read(cx);
                workspace.tab_scroll.scroll_to_item(workspace.active);
            }
        })
        .detach();
        Self(owner.downgrade())
    }

    pub(super) fn style() -> StyleRefinement {
        StyleRefinement::default().w_full().h(TITLE_BAR_HEIGHT + px(TAB_HEIGHT)).flex_shrink_0()
    }
}

impl Render for WorkspaceHeader {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |workspace, cx| {
                column().size_full().child(workspace.titlebar()).child(workspace.repo_tabs(cx))
            })
            .unwrap_or_else(|_| div())
    }
}

impl Workspace {
    fn titlebar(&self) -> TitleBar {
        let title = self.tree().map_or_else(
            || "GitUI".into(),
            |tree| {
                tree.repo.ssh_label().unwrap_or_else(|| {
                    let home = std::env::home_dir();
                    display_path(tree.repo.root(), home.as_deref())
                })
            },
        );
        TitleBar::new().bg(rgb(TOOLBAR)).border_color(rgb(CHROME_RULE)).child(
            row()
                .h_full()
                .flex_1()
                .min_w_0()
                .gap_2()
                .when(self.tree().is_some(), |bar| bar.child(icon(FOLDER, 15., 0x66737d)))
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(rgb(0x46525c))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .when_some(self.tree().and_then(branch_commit_status), |bar, summary| {
                    bar.child(
                        div()
                            .min_w_0()
                            .max_w(px(440.))
                            .text_ellipsis()
                            .px_2()
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(rgb(CONTROL))
                            .text_size(CHIP_FONT_SIZE)
                            .text_color(rgb(0x46525c))
                            .child(summary),
                    )
                })
                .child(div().flex_1().min_w_0())
                .when_some(self.tree(), |bar, tree| {
                    let count = tree
                        .catalog
                        .commit_count
                        .map_or_else(|| "…".into(), |count| count.to_string());
                    bar.child(
                        row()
                            .flex_shrink_0()
                            .ml_2()
                            .pr_2()
                            .gap_1()
                            .text_size(CHIP_FONT_SIZE)
                            .text_color(rgb(MUTED))
                            .child("Commits:")
                            .child(div().font_weight(FontWeight::BOLD).child(count)),
                    )
                }),
        )
    }

    fn repo_tabs(&self, cx: &Context<Self>) -> Div {
        row()
            .h(px(TAB_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(TAB_STRIP))
            .child(
                tab_strip("repositories", &self.tab_scroll)
                    .key_context("RepositoryTabs")
                    .on_action(cx.listener(|this, _: &PreviousRepository, window, cx| {
                        this.step_tab(-1, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &NextRepository, window, cx| {
                        this.step_tab(1, window, cx)
                    }))
                    .children(
                        self.tabs
                            .iter()
                            .enumerate()
                            .map(|(index, tab)| self.repo_tab(index, tab, cx)),
                    ),
            )
            .child(
                row().h_full().border_l_1().border_color(rgb(0x95a0a9)).child(
                    icon_button("open", "Open Repository…", ADD, !self.busy)
                        .ghost()
                        .size(px(31.))
                        .rounded_none()
                        .tooltip("Open Repository (⌘O)")
                        .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx))),
                ),
            )
    }

    fn repo_tab(&self, index: usize, tab: &ProjectTab, cx: &Context<Self>) -> Stateful<Div> {
        let (name, path) = match &tab.location {
            ProjectLocation::Local(path) => (repo_tab_name(path, None), path.display().to_string()),
            ProjectLocation::Ssh { ssh } => {
                (repo_tab_name(ssh.path(), Some(ssh.hostname())), ssh.to_string())
            }
        };
        let dirty = tab.has_changes();
        let id = tab.id;
        let reorderable = !self.busy && self.tabs.len() > 1;
        let active = self.active == index;
        let drag = self.tab_drag.clone();
        let select = cx.listener(move |this, _: &(), window, cx| {
            this.select_repo_tab(index, window, cx);
        });
        row()
            .id(("repository", id))
            .h_full()
            .max_w(px(208.))
            .flex_shrink_0()
            .pr_1()
            .border_r_1()
            .border_color(rgb(if active { TOOLBAR } else { 0x98a3ac }))
            .bg(rgb(if active { TOOLBAR } else { TAB_STRIP }))
            .when(!active, |tab| tab.hover(|style| style.bg(rgb(0xb5bec5))))
            .child(
                row()
                    .id("select")
                    .role(Role::Tab)
                    .aria_label(name.clone())
                    .aria_selected(active)
                    .when(active, |tab| tab.track_focus(&self.tab_focus))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .pl(px(10.))
                    .pr_1()
                    .gap_2()
                    .cursor_pointer()
                    .child(icon(FOLDER, 16., if active { 0x48525a } else { 0x707d87 }))
                    .child(div().min_w_0().text_ellipsis().child(name.clone()))
                    .when(dirty, |tab| tab.aria_description("Uncommitted changes"))
                    .child(change_indicator(dirty))
                    .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                    .when(reorderable, |tab| {
                        tab.cursor_grab()
                            .capture_any_mouse_down(move |event, window, cx| {
                                if event.button == MouseButton::Left {
                                    // Skip GPUI's pressed state, which refreshes the whole window.
                                    window.prevent_default();
                                    drag.update(cx, |drag, _| drag.press(id, event.position));
                                }
                            })
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    if this.tab_drag.update(cx, |drag, _| drag.take_click(id)) {
                                        this.select_repo_tab(index, window, cx);
                                    }
                                }),
                            )
                    })
                    .when(!reorderable && !self.busy, |tab| {
                        tab.on_click(cx.listener(move |this, _, window, cx| {
                            this.select_repo_tab(index, window, cx);
                        }))
                    })
                    .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                        select(&(), window, cx)
                    }),
            )
            .child(
                icon_button("close", &format!("Close {name}"), CLOSE, !self.busy)
                    .text()
                    .w(px(21.))
                    .h(px(21.))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.close_tab(index, window, cx)),
                    ),
            )
    }

    fn select_repo_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_focus.focus(window, cx);
        self.switch_tab(index, window, cx);
    }

    pub(super) fn toolbar(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let width = f32::from(window.viewport_size().width);
        #[cfg(target_os = "macos")]
        let herdr = Some(
            icon_button("herdr", "Focus in Herdr", HERDR, !self.busy)
                .bg(rgb(CONTROL))
                .on_click(cx.listener(|this, _, window, cx| this.focus_herdr(window, cx))),
        );
        #[cfg(not(target_os = "macos"))]
        let herdr: Option<Button> = None;
        let controls_width = width
            - (width * BRANCH_WIDTH_RATIO).min(BRANCH_MAX_WIDTH)
            - if herdr.is_some() { 34. } else { 0. };
        band(TOOLBAR_HEIGHT, TOOLBAR)
            .px_1()
            .border_b_0()
            .child(
                row()
                    .flex_1()
                    .gap_1()
                    .child(
                        icon_button("locations", "Toggle Locations", SIDEBAR, true)
                            .selected(self.settings.show_locations)
                            .bg(rgb(if self.settings.show_locations { 0xd1d8de } else { CONTROL }))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_locations(cx))),
                    )
                    .child(
                        icon_button("refresh", "Refresh", REFRESH, !self.busy)
                            .bg(rgb(CONTROL))
                            .tooltip("Refresh (⌘R)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.update(Update::Refresh, window, cx)
                            })),
                    )
                    .child(self.diff_mode_button(cx))
                    .child(
                        icon_button("github", "GitHub", GITHUB, !self.busy)
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, window, cx| this.github(window, cx))),
                    )
                    .children(herdr)
                    .children(self.app_buttons(controls_width, tree.repo.is_local(), cx)),
            )
            .child(self.branch_field(tree, cx))
            .child(
                row()
                    .flex_1()
                    .justify_end()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .when_some(self.toolbar_status(), |bar, status| {
                        bar.child(div().min_w_0().text_ellipsis().child(status))
                    })
                    .child(self.sync_button(SyncAction::Pull, &tree.catalog.sync, cx))
                    .child(self.sync_button(SyncAction::Push, &tree.catalog.sync, cx)),
            )
    }

    pub(super) fn tree_mode_button(&self, cx: &Context<Self>) -> Button {
        let (label, asset) = if self.tab().unwrap().files.tree_view() {
            ("View as List", LIST)
        } else {
            ("View as Tree", TREE)
        };
        icon_button("tree-mode", label, asset, true)
            .ghost()
            .size(px(23.))
            .p_0()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_tree_view(cx)))
    }

    fn diff_mode_button(&self, cx: &Context<Self>) -> Button {
        let (label, asset) = if self.tab().unwrap().split_diff {
            ("Switch to unified diff", SPLIT_DIFF)
        } else {
            ("Switch to side-by-side diff", UNIFIED_DIFF)
        };
        icon_button("diff-mode", label, asset, true)
            .bg(rgb(CONTROL))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_diff_layout(cx)))
    }

    fn sync_button(
        &self,
        action: SyncAction,
        targets: &SyncTargets,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (id, label, arrow) = match action {
            SyncAction::Pull => ("pull", "Pull", DOWN),
            SyncAction::Push => ("push", "push", UP),
            _ => unreachable!(),
        };
        let tooltip = targets.upstream_label().map_or_else(
            || format!("{label} requires a remote upstream"),
            |upstream| {
                if action == SyncAction::Pull {
                    format!("Pull from {upstream} (fast-forward only)")
                } else {
                    format!("Push to {upstream}")
                }
            },
        );
        let options = self.sync_options(action, targets, cx);
        row()
            .id(id)
            .flex_shrink_0()
            .child(
                icon_button(
                    "primary",
                    label,
                    arrow,
                    self.sync_available() && targets.allows(action),
                )
                .bg(rgb(CONTROL))
                .px_0()
                .rounded_none()
                .rounded_tl(px(2.))
                .rounded_bl(px(2.))
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, window, cx| this.sync(action, window, cx))),
            )
            .child(div().w(px(1.)).h(px(27.)).bg(rgb(0xcbd3d9)))
            .child(options)
    }

    fn sync_options(
        &self,
        action: SyncAction,
        targets: &SyncTargets,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let push = action == SyncAction::Push;
        let (label, check) = if push {
            ("push options", SyncAction::Push)
        } else {
            ("Pull options", SyncAction::Fetch)
        };
        let enabled = self.sync_available() && targets.allows(check);
        let trigger = icon_button("options", label, CARET, enabled)
            .bg(rgb(CONTROL))
            .px_0()
            .w(px(19.))
            .rounded_none()
            .rounded_tr(px(2.))
            .rounded_br(px(2.));
        if !enabled {
            return trigger.into_any_element();
        }
        let workspace = cx.weak_entity();
        if push {
            return PushMenu(trigger, workspace).into_any_element();
        }
        trigger
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let workspace = workspace.clone();
                menu.item(PopupMenuItem::new("Fetch All Remotes").on_click(move |_, window, cx| {
                    let workspace = workspace.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = workspace
                            .update(cx, |this, cx| this.sync(SyncAction::Fetch, window, cx));
                    });
                }))
            })
            .into_any_element()
    }

    pub(super) fn detail_tabs(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        band(PANE_HEADER_HEIGHT, TOOLBAR)
            .px_0()
            .border_b_0()
            .child(
                detail_tab(
                    "summary",
                    "Summary".into(),
                    "Summary".into(),
                    tree.detail_file.is_none(),
                )
                .min_w(px(106.))
                .on_click(
                    cx.listener(|this, _, window, cx| this.show_detail_file(None, window, cx)),
                ),
            )
            .child(tab_strip("detail-tabs", &self.tab().unwrap().detail_scroll).children(
                (0..tree.file_count()).map(|index| {
                    let (file, _) = tree.file(index);
                    let name = repo_name(&file.path).into_owned();
                    let path = file.path.display().to_string();
                    detail_tab(("detail", index), name, path, tree.detail_file == Some(index))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_detail_file(Some(index), window, cx)
                        }))
                }),
            ))
    }
}

impl Workspace {
    fn branch_field(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        let status = &tree.catalog.status;
        let failures = &self.tab().unwrap().failures;
        let live = failures.front().filter(|_| self.error_panel == Some(ErrorPanel::Live));
        row()
            .h(px(26.))
            .w(relative(BRANCH_WIDTH_RATIO))
            .max_w(px(BRANCH_MAX_WIDTH))
            .px_2()
            .gap_2()
            .rounded(px(2.))
            .bg(rgb(CONTROL))
            .when(failures.is_empty(), |field| field.child(icon(BRANCH, 14., MUTED)))
            .when(!failures.is_empty(), |field| {
                field.child(
                    compact_button("command-errors", "Command error history", true)
                        .ghost()
                        .w(px(24.))
                        .h(px(22.))
                        .p_0()
                        .flex_shrink_0()
                        .child(
                            row()
                                .w(px(18.))
                                .h(px(14.))
                                .flex_shrink_0()
                                .rounded(px(3.))
                                .border_1()
                                .border_color(rgb(MUTED))
                                .child(icon(PROMPT, 8., MUTED))
                                .child(icon(ALERT, 8., 0xb4232d)),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            let open = !matches!(this.error_panel, Some(ErrorPanel::History(_)));
                            this.show_error_panel(
                                open.then_some(ErrorPanel::History(0)),
                                window,
                                cx,
                            );
                        })),
                )
            })
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .gap_1()
                    .text_size(px(13.))
                    .when(live.is_some(), |row| {
                        row.child(
                            div()
                                .rounded(px(3.))
                                .px_1()
                                .bg(rgb(0xe78a16))
                                .text_color(rgb(0xffffff))
                                .child("failed:"),
                        )
                    })
                    .child(div().min_w_0().text_ellipsis().child(
                        live.map_or_else(|| status.branch.clone(), |f| f.command.label().into()),
                    )),
            )
            .child(change_indicator(status.has_changes()).mr_1())
    }
}

pub(in crate::workspace) fn branch_commit_status(tree: &Worktree) -> Option<String> {
    let head = tree.catalog.head.as_deref()?;
    let short = short_id;
    let unfiltered = !tree.catalog.filter.has_hidden() && tree.catalog.filter.search.is_none();
    let total = unfiltered.then_some(tree.catalog.commit_count).flatten();
    let order = |index: usize| match total {
        Some(total) => format!("#{}/{total}", index + 1),
        None => format!("#{}", index + 1),
    };
    let base = match tree.catalog.graph.head {
        Some(index) => {
            format!("{} @ {} ({})", tree.catalog.status.branch, short(head), order(index))
        }
        None => format!("{} @ {}", tree.catalog.status.branch, short(head)),
    };
    let selected = match tree.page {
        Page::Working => None,
        Page::Commit(index) if tree.catalog.graph.head == Some(index) => None,
        Page::Commit(index) => {
            Some(format!("Commit {} ({})", short(tree.catalog.commits[index].id()), order(index)))
        }
        Page::Compare { base, head } => Some(format!("Compare {} → {}", order(base), order(head))),
    };
    Some(match selected {
        Some(selected) => format!("{base}  ·  {selected}"),
        None => base,
    })
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn change_indicator(dirty: bool) -> Div {
    div().size(px(6.)).flex_shrink_0().when(dirty, |dot| dot.rounded_full().bg(rgb(0xa4762a)))
}

fn tab_strip(id: &'static str, scroll: &ScrollHandle) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::TabList)
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_x_scroll()
        .track_scroll(scroll)
}

fn detail_tab(
    id: impl Into<gpui::ElementId>,
    name: String,
    path: String,
    active: bool,
) -> Stateful<Div> {
    let name = SharedString::from(name);
    row()
        .id(id)
        .role(Role::Tab)
        .aria_label(path.clone())
        .aria_selected(active)
        .h_full()
        .px_4()
        .max_w(px(180.))
        .flex_shrink_0()
        .justify_center()
        .cursor_pointer()
        .border_r_1()
        .border_color(rgb(CHROME_RULE))
        .text_size(px(13.))
        .map(|tab| {
            if active {
                tab.bg(rgb(PAPER)).border_color(rgb(PAPER)).font_weight(FontWeight::MEDIUM)
            } else {
                tab.text_color(rgb(MUTED)).hover(|style| style.bg(rgb(CONTROL)))
            }
        })
        .child(div().min_w_0().text_ellipsis().child(name))
        .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
}

fn icon_button(id: &'static str, label: &str, asset: &'static str, enabled: bool) -> Button {
    compact_button(id, label, enabled).child(icon(
        asset,
        14.,
        if enabled { 0x42515e } else { 0x8b959d },
    ))
}

pub(super) fn compact_button(id: impl Into<ElementId>, label: &str, enabled: bool) -> Button {
    compact_icon_button(id, label, enabled).tooltip(label.to_owned())
}

pub(super) fn compact_icon_button(id: impl Into<ElementId>, label: &str, enabled: bool) -> Button {
    Button::new(id)
        .small()
        .secondary()
        .rounded(px(2.))
        .shadow_none()
        .w(px(30.))
        .h(px(27.))
        .accessibility_label(label.to_owned())
        .disabled(!enabled)
}

pub(super) fn icon(asset: &'static str, size: f32, color: u32) -> Svg {
    svg().data(asset.as_bytes()).size(px(size)).flex_shrink_0().text_color(rgb(color))
}
