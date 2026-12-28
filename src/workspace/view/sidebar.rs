use gitui_rs::git::{RefGroup, Reference, history::RefScope};
use gpui::{
    AnyElement, App, Axis, ClickEvent, Context, Div, DragMoveEvent, ElementId, FontWeight,
    MouseButton, MouseUpEvent, Stateful, Window, div, prelude::*, px, rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    resizable::resize_handle,
};

use super::{
    PANE_HEADER_HEIGHT, Sidebar, Workspace, Worktree, band, column, disclosure, row, scroll,
};

const PANEL: u32 = 0xeceff1;
const SIDEBAR: u32 = 0xe1e2e3;
const LOCATION_TEXT: u32 = 0x535d65;
const LOCATION_ROW_HEIGHT: f32 = 19.;
const LOCATION_INDENT: f32 = 18.;
const REMOTE_BRANCH_INDENT: f32 = 30.;

mod worktrees;

impl Workspace {
    pub(super) fn locations(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let content = scroll("refs")
            .when(
                tree.catalog.status_pending
                    && self.tab().is_some_and(|tab| tab.refresh_error.is_none()),
                |panel| panel.child(super::notice("Loading branches and tags…")),
            )
            .children(
                tree.catalog.locations.iter().map(|group| self.location_group(tree, group, cx)),
            )
            .when_some(tree.catalog.worktrees.as_deref(), |panel, list| {
                panel.child(self.worktrees_group(tree, list, cx))
            })
            .when_some(tree.catalog.worktrees_error.as_deref(), |panel, error| {
                panel.child(super::notice(error.to_owned()))
            });
        self.sidebar(Sidebar::Locations, content, window, cx)
    }

    fn location_group(
        &self,
        tree: &Worktree,
        group: &RefGroup,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = group.title;
        let remotes = group.remote_branches();
        let count = remotes.as_ref().map_or(group.refs.len(), |remotes| remotes.len());
        let expanded = count > 0 && self.tab().unwrap().open_groups.contains(title);
        let label = format!("{} ({count})", title.to_uppercase());
        let toggle = cx.listener(move |this, _, _, cx| this.toggle_group(title, cx));
        column()
            .id(title)
            .child(
                location_row()
                    .font_weight(FontWeight::BOLD)
                    .child(location_disclosure(label, expanded, (count > 0).then_some(toggle)))
                    .when(group.supports_visibility() && count > 0, |header| {
                        let hidden = group
                            .refs
                            .iter()
                            .all(|reference| tree.catalog.filter.is_hidden(group, reference));
                        header.child(visibility_button(
                            title,
                            RefScope::Group,
                            hidden,
                            self.busy,
                            cx,
                        ))
                    }),
            )
            .when(expanded, |section| match remotes {
                Some(remotes) => section.children(remotes.into_iter().map(|(remote, branches)| {
                    self.location_remote(tree, group, remote, &branches, cx)
                })),
                None => section.children(group.refs.iter().map(|reference| {
                    self.location_ref(tree, group, reference, &reference.name, LOCATION_INDENT, cx)
                })),
            })
    }

    fn location_remote(
        &self,
        tree: &Worktree,
        group: &RefGroup,
        name: &str,
        branches: &[(&str, &Reference)],
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let expanded = !self.tab().unwrap().closed_remotes.contains(name);
        let hidden =
            branches.iter().all(|(_, reference)| tree.catalog.filter.is_hidden(group, reference));
        let remote = name.to_owned();
        let toggle = cx.listener(move |this, _, _, cx| this.toggle_remote(&remote, cx));
        column()
            .id((ElementId::from("remote"), name.to_owned()))
            .child(
                location_row()
                    .child(location_disclosure(name.to_owned(), expanded, Some(toggle)))
                    .child(visibility_button(
                        group.title,
                        RefScope::Remote(name.to_owned()),
                        hidden,
                        self.busy,
                        cx,
                    )),
            )
            .when(expanded, |remote| {
                remote.children(branches.iter().map(|(branch, reference)| {
                    self.location_ref(tree, group, reference, branch, REMOTE_BRANCH_INDENT, cx)
                }))
            })
    }

    fn location_ref(
        &self,
        tree: &Worktree,
        group: &RefGroup,
        reference: &Reference,
        label: &str,
        indent: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = group.title;
        let name = &reference.name;
        let hidden = tree.catalog.filter.is_hidden(group, reference);
        let row = location_row()
            .id((ElementId::from("reference"), name.clone()))
            .pl(px(indent))
            .when(hidden, |row| row.text_color(rgb(0x7f858a)))
            .when(title == "Branches" && *name == tree.catalog.status.branch, |row| {
                row.font_weight(FontWeight::BOLD)
            })
            .child(div().flex_1().min_w_0().text_ellipsis().child(label.to_owned()))
            .when(group.supports_visibility(), |row| {
                row.child(visibility_button(
                    title,
                    RefScope::Branch(name.clone()),
                    hidden,
                    self.busy,
                    cx,
                ))
            });
        let target = name.clone();
        let row =
            row.role(gpui::Role::Button).aria_label(target.clone()).cursor_pointer().on_click(
                cx.listener(move |this, _, window, cx| {
                    this.focus_ref(title, &target, window, cx);
                }),
            );
        if group.is_remote() {
            return if self.busy {
                row.into_any_element()
            } else {
                super::history::branch_context_menu(row, tree, group, reference, cx)
            };
        }
        if !group.is_tags() {
            return row.into_any_element();
        }
        if self.busy {
            return row.into_any_element();
        }
        super::history::tag_context_menu(row, tree, reference, self.sync_available(), cx)
    }

    fn history_tabs(&self, cx: &Context<Self>) -> Div {
        let files = self.tab().unwrap().files.visible;
        let tab = |label: &'static str, show_files| {
            let active = files == show_files;
            row()
                .id(label)
                .role(gpui::Role::Tab)
                .aria_label(label)
                .flex_1()
                .h_full()
                .justify_center()
                .cursor_pointer()
                .border_b_2()
                .border_color(rgb(if active { 0x0078d4 } else { 0xe4e6e8 }))
                .text_color(rgb(if active { 0x222c34 } else { 0x606b75 }))
                .hover(|style| style.bg(rgb(0xeaedf0)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(tab) = this.tab_mut() {
                        tab.files.set_visible(show_files, &tab.tree);
                        if show_files {
                            this.files_focus.focus(window, cx);
                        } else {
                            this.focus.focus(window, cx);
                        }
                        cx.notify();
                    }
                }))
        };
        band(PANE_HEADER_HEIGHT, 0xf5f6f7)
            .px_0()
            .relative()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(tab("Commits", false))
            .child(tab("Files", true))
            .when(files, |bar| {
                bar.child(row().absolute().right(px(4.)).child(self.tree_mode_button(cx)))
            })
    }

    pub(super) fn sidebar_width(&self, pane: Sidebar, viewport: f32) -> f32 {
        let preferred = match pane {
            Sidebar::Locations => self.settings.locations_width,
            Sidebar::Commits => self.settings.commits_width,
        };
        pane.fit_width(preferred, viewport)
    }

    pub(super) fn sidebar(
        &self,
        pane: Sidebar,
        content: impl IntoElement,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (header, background) = match pane {
            Sidebar::Locations => (pane_header("Locations", SIDEBAR), SIDEBAR),
            Sidebar::Commits => (self.history_tabs(cx), PANEL),
        };
        let width = px(self.sidebar_width(pane, window.viewport_size().width.into()));
        column()
            .relative()
            .w(width)
            .flex_shrink_0()
            .bg(rgb(background))
            .child(header)
            .child(content)
    }

    pub(super) fn sidebar_handles(&self, window: &Window, cx: &Context<Self>) -> Div {
        let viewport = window.viewport_size().width.into();
        let locations = self.locations_width(viewport);
        let commits = self.sidebar_width(Sidebar::Commits, viewport);

        // Paint after all panes so both sides of each divider receive pointer events.
        div()
            .absolute()
            .inset_0()
            .when(self.settings.show_locations, |layer| {
                layer.child(self.sidebar_handle(Sidebar::Locations, 0., locations, cx))
            })
            .child(self.sidebar_handle(Sidebar::Commits, locations, commits, cx))
    }

    fn sidebar_handle(&self, pane: Sidebar, left: f32, width: f32, cx: &Context<Self>) -> Div {
        div().absolute().left(px(left + width)).h_full().child(
            resize_handle(("resize-sidebar", pane as usize), Axis::Horizontal)
                .on_drag(pane, |_, _, _, cx| cx.new(|_| SidebarDrag))
                .on_drag_move(cx.listener(
                    move |this, event: &DragMoveEvent<Sidebar>, window, cx| {
                        if *event.drag(cx) != pane {
                            return;
                        }
                        let viewport = window.viewport_size().width.into();
                        let requested = (event.event.position.x - px(left)).into();
                        let next = pane.fit_width(requested, viewport);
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

    pub(super) fn finish_resize(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left {
            self.save_settings(cx);
        }
    }
}

fn location_row() -> Div {
    row()
        .h(px(LOCATION_ROW_HEIGHT))
        .pl_1()
        .gap_1()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(rgb(LOCATION_TEXT))
        .hover(|style| style.bg(rgb(0xcdd2d5)))
}

fn location_disclosure(
    label: String,
    expanded: bool,
    toggle: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    row()
        .id("disclosure")
        .h_full()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(disclosure(expanded, 0xa3a7aa))
        .child(div().text_ellipsis().child(label.clone()))
        .when_some(toggle, |header, toggle| {
            header
                .role(gpui::Role::Button)
                .aria_label(label)
                .aria_expanded(expanded)
                .cursor_pointer()
                .on_click(toggle)
        })
}

fn visibility_button(
    title: &'static str,
    scope: RefScope,
    hidden: bool,
    busy: bool,
    cx: &Context<Workspace>,
) -> Div {
    let (action, icon) = if hidden { ("Show", "eye-off") } else { ("Hide", "eye") };
    let name = match &scope {
        RefScope::Group => title,
        RefScope::Remote(name) | RefScope::Branch(name) => name,
    };
    let label = format!("{action} {name}");
    div().flex_shrink_0().child(
        Button::new("visibility")
            .ghost()
            .with_size(px(LOCATION_ROW_HEIGHT))
            .accessibility_label(label.clone())
            .tooltip(label)
            .disabled(busy)
            .child(svg().path(format!("icons/{icon}.svg")).size(px(14.)).text_color(rgb(0x737779)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_location(title, &scope, window, cx);
            })),
    )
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
