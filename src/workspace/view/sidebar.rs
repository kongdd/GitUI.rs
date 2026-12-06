use gpui::{
    Axis, Context, Div, DragMoveEvent, FontWeight, MouseButton, MouseUpEvent, Window, div,
    prelude::*, px, rgb,
};
use gpui_component::resizable::{HandleEdge, resize_handle};

use super::{
    HOVER, MUTED, PANE_HEADER_HEIGHT, Sidebar, Workspace, Worktree, band, column, disclosure, row,
    scroll,
};

const PANEL: u32 = 0xeceff1;
const SIDEBAR: u32 = 0xe2e6e8;

impl Workspace {
    pub(super) fn locations(&self, tree: &Worktree, window: &Window, cx: &Context<Self>) -> Div {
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
