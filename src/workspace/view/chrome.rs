use gitui_rs::chrome::{display_path, repo_name};
use gitui_rs::git::{SyncAction, SyncTargets};
use gpui::{
    Anchor, Context, Div, FontWeight, Role, SharedString, Stateful, Svg, div, prelude::*, px,
    relative, rgb, svg,
};
use gpui_component::{
    Disableable, Selectable, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};

use super::{MUTED, PANE_HEADER_HEIGHT, PAPER, SELECTED, Workspace, Worktree, band, row};
use crate::workspace::Update;

const TAB_STRIP: u32 = 0xa8b1b9;
const TOOLBAR: u32 = 0xc4cad0;
const CONTROL: u32 = 0xdce1e5;
const CHROME_RULE: u32 = 0xb1bac1;

macro_rules! outline {
    ($path:literal) => {
        concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/></svg>"#)
    };
}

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
const ADD: &str = outline!("M8 3.5v9M3.5 8h9");
const CLOSE: &str = outline!("m4.5 4.5 7 7m0-7-7 7");
const SIDEBAR: &str = outline!("M2 3h12v10H2zM6 3v10");
const REFRESH: &str = outline!("M13 7a5 5 0 1 0-.9 4M13 3.5V7H9.5");
const UNIFIED_DIFF: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="4" rx="1"/><rect x="2" y="9" width="12" height="4" rx="1"/></svg>"#;
const SPLIT_DIFF: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="2" width="5" height="12" rx="1"/><rect x="9" y="2" width="5" height="12" rx="1"/></svg>"#;
const GITHUB: &str = solid!(
    "M8 0a8 8 0 0 0-2.53 15.59c.4.07.55-.17.55-.38l-.01-1.49c-2.23.49-2.7-.95-2.7-.95-.36-.93-.89-1.18-.89-1.18-.73-.5.06-.49.06-.49.8.06 1.22.82 1.22.82.72 1.22 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.65-.89-3.65-3.96 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.22 2.2.82a7.65 7.65 0 0 1 4.01 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.28.82 2.15 0 3.08-1.88 3.75-3.67 3.95.29.25.54.73.54 1.48l-.01 2.23c0 .21.14.46.55.38A8 8 0 0 0 8 0Z"
);
const BRANCH: &str = outline!(
    "M4 6v4m2.5-1c3 0 5.5-1.5 5.5-4M6 4a2 2 0 1 1-4 0 2 2 0 0 1 4 0m0 8a2 2 0 1 1-4 0 2 2 0 0 1 4 0m8-9a2 2 0 1 1-4 0 2 2 0 0 1 4 0"
);

impl Workspace {
    pub(super) fn titlebar(&self) -> TitleBar {
        let title = self.tree().map_or_else(
            || "GitUI".into(),
            |tree| {
                let home = std::env::home_dir();
                display_path(tree.repo.root(), home.as_deref())
            },
        );
        TitleBar::new()
            .bg(rgb(TOOLBAR))
            .border_color(rgb(CHROME_RULE))
            .child(
                row()
                    .h_full()
                    .min_w_0()
                    .gap_2()
                    .when(self.tree().is_some(), |bar| {
                        bar.child(icon(FOLDER, 15., 0x66737d))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(rgb(0x46525c))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    ),
            )
    }

    pub(super) fn repo_tabs(&self, cx: &Context<Self>) -> Div {
        row()
            .h(px(32.))
            .flex_shrink_0()
            .bg(rgb(TAB_STRIP))
            .child(
                row()
                    .id("repositories")
                    .role(Role::TabList)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(
                        self.tabs
                            .iter()
                            .enumerate()
                            .map(|(index, tab)| self.repo_tab(index, &tab.tree, cx)),
                    ),
            )
            .child(
                row()
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(0x95a0a9))
                    .child(
                        icon_button("open", "Open Repository…", ADD, !self.busy)
                            .ghost()
                            .size(px(31.))
                            .rounded_none()
                            .tooltip("Open Repository (⌘O)")
                            .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx))),
                    ),
            )
    }

    fn repo_tab(&self, index: usize, tree: &Worktree, cx: &Context<Self>) -> Stateful<Div> {
        let root = tree.repo.root();
        let name = repo_name(root).into_owned();
        let path = root.display().to_string();
        let active = self.active == index;
        row()
            .id(("repository", index))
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
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .pl(px(10.))
                    .pr_1()
                    .gap_2()
                    .cursor_pointer()
                    .child(icon(FOLDER, 16., if active { 0x48525a } else { 0x707d87 }))
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .when(active, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .child(name.clone()),
                    )
                    .when(tree.catalog.status.has_changes(), |tab| {
                        tab.aria_description("Uncommitted changes")
                            .child(change_dot())
                    })
                    .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.switch_tab(index, window, cx)),
                    ),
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

    pub(super) fn toolbar(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        band(39., TOOLBAR)
            .px_1()
            .border_b_0()
            .child(
                row()
                    .flex_1()
                    .gap_1()
                    .child(
                        icon_button("locations", "Toggle Locations", SIDEBAR, true)
                            .selected(self.settings.show_locations)
                            .bg(rgb(if self.settings.show_locations {
                                0xd1d8de
                            } else {
                                CONTROL
                            }))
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
                    .children(self.diff_modes(cx))
                    .child(
                        icon_button("github", "GitHub", GITHUB, !self.busy)
                            .bg(rgb(CONTROL))
                            .on_click(cx.listener(|this, _, window, cx| this.github(window, cx))),
                    ),
            )
            .child(branch_field(tree))
            .child(
                row()
                    .flex_1()
                    .justify_end()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .when_some(
                        if self.busy {
                            Some("Working…")
                        } else {
                            self.sync_status
                        },
                        |bar, status| bar.child(div().min_w_0().text_ellipsis().child(status)),
                    )
                    .child(self.sync_button(SyncAction::Pull, &tree.catalog.sync, cx))
                    .child(self.sync_button(SyncAction::Push, &tree.catalog.sync, cx)),
            )
    }

    fn diff_modes(&self, cx: &Context<Self>) -> [Button; 2] {
        let split = self.tabs[self.active].split_diff;
        [
            (false, "Unified diff", UNIFIED_DIFF),
            (true, "Side-by-side diff", SPLIT_DIFF),
        ]
        .map(|(layout, label, asset)| {
            let selected = layout == split;
            icon_button(label, label, asset, true)
                .selected(selected)
                .bg(rgb(if selected { SELECTED } else { CONTROL }))
                .on_click(cx.listener(move |this, _, _, cx| this.set_diff_layout(layout, cx)))
        })
    }

    fn sync_button(
        &self,
        action: SyncAction,
        targets: &SyncTargets,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (id, label, arrow, options, extra, extra_label) = match action {
            SyncAction::Pull => (
                "pull",
                "Pull",
                DOWN,
                "Pull options",
                SyncAction::Fetch,
                "Fetch All Remotes",
            ),
            SyncAction::Push => (
                "push",
                "Push",
                UP,
                "Push options",
                SyncAction::CheckPush,
                "Check Push (Dry Run)",
            ),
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
        let workspace = cx.weak_entity();
        row()
            .id(id)
            .flex_shrink_0()
            .child(
                icon_button(
                    "primary",
                    label,
                    arrow,
                    !self.busy && targets.allows(action),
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
            .child(
                icon_button(
                    "options",
                    options,
                    CARET,
                    !self.busy && targets.allows(extra),
                )
                .bg(rgb(CONTROL))
                .px_0()
                .w(px(19.))
                .rounded_none()
                .rounded_tr(px(2.))
                .rounded_br(px(2.))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let workspace = workspace.clone();
                    menu.item(
                        PopupMenuItem::new(extra_label).on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| this.sync(extra, window, cx));
                        }),
                    )
                }),
            )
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
            .child(
                row()
                    .id("detail-tabs")
                    .role(Role::TabList)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.tabs[self.active].detail_scroll)
                    .children((0..tree.file_count()).map(|index| {
                        let (file, _) = tree.file(index);
                        let name = repo_name(&file.path).into_owned();
                        let path = file.path.display().to_string();
                        detail_tab(
                            ("detail", index),
                            name,
                            path,
                            tree.detail_file == Some(index),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.show_detail_file(Some(index), window, cx)
                            },
                        ))
                    })),
            )
    }
}

fn branch_field(tree: &Worktree) -> Div {
    let status = &tree.catalog.status;
    row()
        .h(px(26.))
        .w(relative(0.42))
        .max_w(px(400.))
        .px_2()
        .gap_2()
        .rounded(px(2.))
        .bg(rgb(CONTROL))
        .child(icon(BRANCH, 14., MUTED))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_center()
                .text_ellipsis()
                .text_size(px(13.))
                .child(status.branch.clone()),
        )
        .child(
            div()
                .w(px(6.))
                .mr_1()
                .flex_shrink_0()
                .children(status.has_changes().then(change_dot)),
        )
}

fn change_dot() -> Div {
    div()
        .size(px(6.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(0xa4762a))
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
                tab.bg(rgb(PAPER))
                    .border_color(rgb(PAPER))
                    .font_weight(FontWeight::MEDIUM)
            } else {
                tab.text_color(rgb(MUTED))
                    .hover(|style| style.bg(rgb(CONTROL)))
            }
        })
        .child(div().min_w_0().text_ellipsis().child(name))
        .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
}

fn icon_button(id: &'static str, label: &str, asset: &'static str, enabled: bool) -> Button {
    Button::new(id)
        .small()
        .secondary()
        .rounded(px(2.))
        .shadow_none()
        .w(px(30.))
        .h(px(27.))
        .accessibility_label(label.to_owned())
        .tooltip(label.to_owned())
        .disabled(!enabled)
        .child(icon(asset, 14., if enabled { 0x42515e } else { 0x8b959d }))
}

fn icon(asset: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .data(asset.as_bytes())
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}
