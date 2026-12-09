#[cfg(test)]
#[path = "../../../tests/workspace/image_layout.rs"]
mod tests;

use std::sync::Arc;

use gitui_rs::{
    git::{Area, ChangedFile, HunkAction},
    patch::{Patch, Preview, path_change_spans},
    ui::repo_name,
};
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, HighlightStyle, MouseButton, ObjectFit,
    RenderImage, Stateful, StyledText, div, img, prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme,
    button::{ButtonCustomVariant, ButtonVariants},
    menu::ContextMenuExt,
};

use super::{
    ChangeSelection, HOVER, MUTED, PAPER, UNTRACKED, Workspace, Worktree, changes::action_button,
    column, diff, disclosure, line_counts, notice, row, scroll,
};
use crate::workspace::{FilePreview, HunkTarget};

pub(super) const EXPAND_CONTROL_HEIGHT: f32 = 29.;
const RENAME_ARROW: &str = " → ";

impl Workspace {
    pub(super) fn focused_file(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let (file, change) = tree.file(index);
        let scroll_id = change.map_or_else(
            || ("focused-file", index).into(),
            |change| {
                let path = ElementId::Path(tree.repo.root().join(&file.path).into());
                ElementId::NamedChild(Arc::new(path), change.area.title().into())
            },
        );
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
                    .child(div().flex_1().min_w_0().child(file_path(file, false)))
                    .when_some(file.stats, |row, stats| row.child(line_counts(stats)))
                    .children(self.change_actions(ChangeSelection::File(index), cx)),
            )
            .child(scroll(scroll_id).children(self.patch_preview(tree, index, cx)))
    }

    pub(super) fn expand_control(&self, tree: &Worktree, cx: &Context<Self>) -> Stateful<Div> {
        let expanded = tree.previews.all_expanded(tree.file_count());
        let label = if expanded { "Collapse all" } else { "Expand all" };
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

    pub(super) fn file(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        column()
            .id(("file", index))
            .child(self.file_header(tree, index, None, cx))
            .children(self.patch_preview(tree, index, cx))
    }

    pub(super) fn file_header(
        &self,
        tree: &Worktree,
        index: usize,
        pin: Option<gpui::Pixels>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (file, change) = tree.file(index);
        let expanded = tree.previews.is_expanded(index);
        let working = change.is_some();
        let area = change.map(|change| change.area);
        let untracked = area == Some(Area::Untracked);
        let background = match (area, expanded) {
            (Some(Area::Untracked), _) => UNTRACKED,
            (Some(Area::Working), _) => 0xd8e9f5,
            (_, true) => 0xa7cce7,
            (_, false) => 0xb2d3ea,
        };
        let background = rgb(background);
        let highlight = background.blend(rgb(0xffffff).opacity(0.5));
        row()
            .id(("file-header", index))
            .focusable()
            .tab_stop(false)
            .focus(|style| style.bg(highlight))
            .hover(|style| style.bg(highlight))
            .h(px(file_header_height(working)))
            .border_t_1()
            .border_color(rgb(PAPER))
            .block_mouse_except_scroll()
            .flex_shrink_0()
            .px(if working { px(4.) } else { px(8.) })
            .bg(background)
            .gap_2()
            .child(
                row()
                    .id("show-diff")
                    .role(gpui::Role::Button)
                    .aria_label(match file.code {
                        'D' => format!("Deleted: {}", file.path.display()),
                        'R' => format!("Renamed: {}", file_label(file)),
                        _ => file_label(file),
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
                            label.when(working || file.old_path.is_some(), |label| {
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
                    .child(file_path(file, working))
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
            Preview::Ready(Ok(FilePreview::Image { before, after, deleted, patch })) => column()
                .child(
                    row()
                        .items_stretch()
                        .gap_x(px(1.))
                        .bg(rgb(super::BORDER))
                        .child(image_pane(
                            "Before",
                            before.as_ref().map(|image| image.read(cx)),
                            *deleted,
                        ))
                        .child(image_pane(
                            "After",
                            after.as_ref().map(|image| image.read(cx)),
                            false,
                        )),
                )
                .when_some(patch.as_ref(), |view, patch| {
                    view.child(self.text_preview(tree, index, patch, cx))
                })
                .into_any_element(),
            Preview::Ready(Ok(FilePreview::Text(patch))) => {
                self.text_preview(tree, index, patch, cx)
            }
            Preview::Ready(Err(error)) => notice(error.to_string()).into_any_element(),
        })
    }

    fn text_preview(
        &self,
        tree: &Worktree,
        index: usize,
        patch: &Patch,
        cx: &Context<Self>,
    ) -> AnyElement {
        if patch.text().is_empty() {
            return notice("No textual changes").into_any_element();
        }
        let tab = self.tab().unwrap();
        let tab_id = tab.message.entity_id();
        let (file, change) = tree.file(index);
        let editable = change
            .zip(patch.snapshot())
            .filter(|(change, snapshot)| tree.repo.can_edit_hunks(change, snapshot));
        let pending = editable
            .zip(self.pending_stage.as_ref().and_then(|pending| pending.hunk()))
            .filter(|((change, snapshot), target)| {
                target.tab == tab_id
                    && *change == &target.change
                    && Arc::ptr_eq(snapshot, &target.patch)
            })
            .map(|(_, target)| target.header.as_str());
        let controls = editable.map(|(change, snapshot)| {
            move |line, header: &str| {
                self.hunk_actions(
                    line,
                    HunkTarget {
                        tab: tab_id,
                        change: change.clone(),
                        patch: snapshot.clone(),
                        header: header.to_owned(),
                    },
                    cx,
                )
            }
        });
        let menu = super::review_menu::ReviewMenu {
            workspace: cx.weak_entity(),
            editor_root: if cfg!(any(target_os = "macos", windows)) {
                tree.review_editor_root(change).map(ToOwned::to_owned)
            } else {
                None
            },
            file: file.clone(),
        };
        let busy = self.busy;
        let pressed = Default::default();
        diff::view(
            patch,
            tab.summary.file_row(index),
            tab.split_diff,
            pending,
            controls.as_ref().map(|controls| controls as _),
            &pressed,
        )
        .on_mouse_down(MouseButton::Left, cx.listener(Self::focus_selection))
        .context_menu(move |popup, _, _| match pressed.take() {
            Some(location) => menu.build(popup, location, busy),
            None => popup,
        })
        .into_any_element()
    }

    fn hunk_actions(&self, line: usize, target: HunkTarget, cx: &Context<Self>) -> Stateful<Div> {
        let target = Arc::new(target);
        let fill = rgb(0xc9d0d6);
        let style = ButtonCustomVariant::new(cx)
            .color(fill.into())
            .foreground(rgb(0x505050).into())
            .hover(rgb(0xbbc6ce).into())
            .active(rgb(0xaebac4).into());
        row()
            .id(("hunk-actions", line))
            .w(px(228.))
            .max_w_full()
            .flex_shrink_0()
            .gap_1()
            .px(px(2.))
            .font_family(cx.theme().font_family.clone())
            .children(
                [(HunkAction::Discard, "Discard Hunk"), (HunkAction::Stage, "Stage Hunk")].map(
                    |(action, label)| {
                        let target = target.clone();
                        action_button(label, !self.busy)
                            .custom(style)
                            .when(!self.busy, |button| button.bg(fill))
                            .label(label)
                            .h(px(19.))
                            .rounded(px(2.))
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_hunk(action, target.clone(), window, cx);
                            }))
                    },
                ),
            )
    }
}

fn image_pane(label: &'static str, image: Option<&Arc<RenderImage>>, deleted: bool) -> Div {
    row()
        .relative()
        .flex_1()
        .min_w_0()
        .justify_center()
        .px_3()
        .py(px(4.))
        .bg(rgb(PAPER))
        .map(|pane| match image {
            Some(image) => pane.child(image_preview(image, deleted)),
            None => pane.child(div().text_size(px(12.)).text_color(rgb(MUTED)).child("No image")),
        })
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left(px(4.))
                .px(px(3.))
                .rounded(px(2.))
                .bg(rgb(PAPER).opacity(0.92))
                .text_size(px(10.))
                .line_height(px(14.))
                .text_color(rgb(MUTED))
                .child(label),
        )
}

fn image_preview(image: &Arc<RenderImage>, deleted: bool) -> Div {
    let size = image.size(0);
    let scale = (360. / size.height.0 as f32).min(1.);
    let width = px(size.width.0 as f32 * scale);
    let height = px(size.height.0 as f32 * scale);
    div()
        .relative()
        .w(width)
        .min_w_0()
        .max_w_full()
        .h(height)
        .child(img(image.clone()).w(width).max_w_full().h(height).object_fit(ObjectFit::Contain))
        .when(deleted, |preview| {
            preview.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top((height - px(2.)).max(px(0.)) / 2.)
                    .h(px(2.))
                    .bg(rgb(0xd1242f)),
            )
        })
}

pub(super) fn file_header_height(working: bool) -> f32 {
    if working { 36. } else { 33. }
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
        .child(div().mt(px(1.)).w(px(7.)).h(px(6.)).rounded(px(1.)).bg(rgb(MUTED)))
}

fn file_label(file: &ChangedFile) -> String {
    match &file.old_path {
        Some(old) => format!("{}{RENAME_ARROW}{}", old.display(), file.path.display()),
        None => file.path.display().to_string(),
    }
}

fn rename_path(old: &str, new: &str) -> StyledText {
    let (removed, added) = path_change_spans(old, new);
    let offset = old.len() + RENAME_ARROW.len();
    let style = |color| HighlightStyle { color: Some(rgb(color).into()), ..Default::default() };
    let red = style(0xff0000);
    let green = style(0x009900);
    let removed = removed.into_iter().map(|span| (span, red));
    let added = added.into_iter().map(|span| (span.start + offset..span.end + offset, green));
    StyledText::new(format!("{old}{RENAME_ARROW}{new}")).with_highlights(removed.chain(added))
}

fn file_path(file: &ChangedFile, working: bool) -> Div {
    if let Some(old) = &file.old_path {
        return div()
            .min_w_0()
            .text_ellipsis()
            .child(rename_path(&old.to_string_lossy(), &file.path.to_string_lossy()));
    }
    if working {
        return div().min_w_0().text_ellipsis().child(file_label(file));
    }
    let path = file.path.as_path();
    row()
        .min_w_0()
        .text_size(px(12.))
        .when_some(path.parent().filter(|dir| !dir.as_os_str().is_empty()), |row, directory| {
            row.child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .text_color(rgb(MUTED))
                    .child(format!("{}/", directory.display())),
            )
        })
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .font_weight(FontWeight::MEDIUM)
                .child(repo_name(path).into_owned()),
        )
}
