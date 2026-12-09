use gitui_rs::git::{RefGroup, Reference};
use gpui::{
    Axis, Context, Div, DragMoveEvent, ElementId, FontWeight, MouseButton, MouseUpEvent, Window,
    div, prelude::*, px, rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    resizable::{HandleEdge, resize_handle},
};

use super::{
    HOVER, MUTED, PANE_HEADER_HEIGHT, Sidebar, Workspace, Worktree, band, column, disclosure, row,
    scroll,
};

const PANEL: u32 = 0xeceff1;
const SIDEBAR: u32 = 0xe2e6e8;
const LOCATIONS_PANE: &str = "locations-pane";

impl Workspace {
    pub(super) fn locations(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
        let content = scroll("refs").pt_1().children(
            tree.catalog.locations.iter().map(|group| self.location_group(tree, group, cx)),
        );
        self.sidebar(Sidebar::Locations, content, window, cx)
    }

    fn location_group(
        &self,
        tree: &Worktree,
        group: &RefGroup,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = group.title;
        let expanded = self.tabs[self.active].open_groups.contains(title) && !group.refs.is_empty();
        let label = format!("{} ({})", title.to_uppercase(), group.refs.len());
        column()
            .id(title)
            .child(
                location_row()
                    .child(
                        row()
                            .id("disclosure")
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(disclosure(expanded, 0x7d8082))
                            .child(div().text_ellipsis().child(label.clone()))
                            .when(!group.refs.is_empty(), |header| {
                                header
                                    .role(gpui::Role::Button)
                                    .aria_label(label)
                                    .aria_expanded(expanded)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_group(title, cx)
                                    }))
                            }),
                    )
                    .when(group.supports_visibility() && !group.refs.is_empty(), |header| {
                        let hidden = group
                            .refs
                            .iter()
                            .all(|reference| tree.catalog.filter.is_hidden(group, reference));
                        header.child(visibility_button(title, None, hidden, self.busy, cx))
                    }),
            )
            .when(expanded, |section| {
                section.children(
                    group
                        .refs
                        .iter()
                        .map(|reference| self.location_ref(tree, group, reference, cx)),
                )
            })
    }

    fn location_ref(
        &self,
        tree: &Worktree,
        group: &RefGroup,
        reference: &Reference,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = group.title;
        let name = &reference.name;
        let hidden = tree.catalog.filter.is_hidden(group, reference);
        location_row()
            .id((ElementId::from("reference"), name.clone()))
            .pl_6()
            .text_size(px(12.))
            .when(hidden, |row| row.text_color(rgb(MUTED)))
            .when(title == "Branches" && *name == tree.catalog.status.branch, |row| {
                row.font_weight(FontWeight::SEMIBOLD)
            })
            .child(div().flex_1().min_w_0().text_ellipsis().child(name.clone()))
            .when(group.supports_visibility(), |row| {
                row.child(visibility_button(title, Some(name.clone()), hidden, self.busy, cx))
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
            .when(pane == Sidebar::Locations, |panel| panel.group(LOCATIONS_PANE))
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
    row().h(px(24.)).px_2().gap_1().hover(|style| style.bg(rgb(HOVER)))
}

fn visibility_button(
    title: &'static str,
    name: Option<String>,
    hidden: bool,
    busy: bool,
    cx: &Context<Workspace>,
) -> Div {
    let (action, icon) = if hidden { ("Show", "eye-off") } else { ("Hide", "eye") };
    let label = format!("{action} {}", name.as_deref().unwrap_or(title));
    div().flex_shrink_0().invisible().group_hover(LOCATIONS_PANE, |style| style.visible()).child(
        Button::new("visibility")
            .ghost()
            .with_size(px(20.))
            .accessibility_label(label.clone())
            .tooltip(label)
            .disabled(busy)
            .child(svg().path(format!("icons/{icon}.svg")).size(px(14.)).text_color(rgb(MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_location(title, name.as_deref(), window, cx);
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
