#[cfg(test)]
#[path = "../../../tests/workspace/image_layout.rs"]
mod tests;

use std::sync::Arc;

use gitui_rs::{
    git::{ChangedFile, HunkAction},
    patch::{Patch, Preview, path_change_spans},
    repository_app::ReviewTarget,
};
use gpui::{
    AnyElement, Context, Div, ElementId, Focusable, FontWeight, HighlightStyle, ObjectFit,
    RenderImage, ScrollHandle, Stateful, StyledText, Window, div, img, prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme,
    button::{ButtonCustomVariant, ButtonVariants},
    menu::{ContextMenuExt, PopupMenuItem},
};

use super::{
    ChangeSelection, MUTED, PAPER, UNTRACKED, Workspace, Worktree, changes::action_button, column,
    diff, disclosure, history::with_history_request, line_counts, notice, row, scroll,
};
use crate::workspace::{
    FilePreview, HunkTarget,
    history::{HistoryRequest, HistoryTarget},
};

pub(super) const FILE_ROW_HEIGHT: f32 = 36.;
const RENAME_ARROW: &str = " → ";

impl Workspace {
    pub(super) fn focused_file(
        &self,
        tree: &Worktree,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (file, change) = tree.file(index);
        self.request_previews([index], cx);
        let scroll_id = change.map_or_else(
            || ("focused-file", index).into(),
            |change| {
                let path = ElementId::Path(tree.repo.root().join(&file.path).into());
                ElementId::NamedChild(Arc::new(path), change.area.title().into())
            },
        );
        let scroll_handle = window
            .use_keyed_state(scroll_id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let preview = self.patch_preview(tree, index, Some(&scroll_handle), window, cx);
        column()
            .flex_1()
            .min_h_0()
            .child(self.file_header(tree, index, None, cx))
            .child(scroll(scroll_id).track_scroll(&scroll_handle).children(preview))
    }

    pub(super) fn file(
        &self,
        tree: &Worktree,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        column()
            .id(("file", index))
            .child(self.file_header(tree, index, None, cx))
            .children(self.patch_preview(tree, index, None, window, cx))
    }

    pub(super) fn file_header(
        &self,
        tree: &Worktree,
        index: usize,
        pin: Option<gpui::Pixels>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (file, _) = tree.file(index);
        let collapsible = tree.detail_file.is_none();
        let expanded = tree.previews.is_expanded(index);
        let background = rgb(file_background(file));
        let highlight = background.blend(rgb(0xffffff).opacity(0.5));
        let header = row()
            .id(("file-header", index))
            .when(collapsible, |row| {
                row.focusable()
                    .tab_stop(false)
                    .focus(|style| style.bg(highlight))
                    .hover(|style| style.bg(highlight))
            })
            .h(px(FILE_ROW_HEIGHT))
            .border_t_1()
            .border_color(rgb(PAPER))
            .block_mouse_except_scroll()
            .flex_shrink_0()
            .px_1()
            .bg(background)
            .gap_2()
            .child(
                row()
                    .id("show-diff")
                    .aria_label(match file.code {
                        'D' => format!("Deleted: {}", file.path.display()),
                        'R' => format!("Renamed: {}", file_label(file)),
                        _ => file_label(file),
                    })
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .when(collapsible, |label| {
                        label
                            .role(gpui::Role::Button)
                            .aria_expanded(expanded)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                this.select_file(index, pin, event.modifiers(), cx);
                            }))
                    })
                    .child(
                        disclosure(expanded, 0x758da0).when(!collapsible, |icon| icon.invisible()),
                    )
                    .child(file_identity(file))
                    .when_some(self.settings.line_stats(file), |label, stats| {
                        label.child(line_counts(stats))
                    }),
            )
            .children(self.change_actions(ChangeSelection::File(index), cx));
        let Some(target) = HistoryTarget::for_stage_file(tree).filter(|_| !self.busy) else {
            return header.into_any_element();
        };
        let workspace = cx.weak_entity();
        let request = HistoryRequest::StageFile(file.path.clone());
        header
            .context_menu(move |menu, _, _| {
                menu.item(with_history_request(
                    PopupMenuItem::new("Move to Staged…"),
                    workspace.clone(),
                    target.clone(),
                    request.clone(),
                ))
            })
            .into_any_element()
    }

    fn patch_preview(
        &self,
        tree: &Worktree,
        index: usize,
        scroll: Option<&ScrollHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(match tree.previews.get(index)? {
            Preview::Loading => return None,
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
                .when_some(
                    patch.as_ref().filter(|_| {
                        let (file, change) = tree.file(index);
                        change.is_none() || self.settings.show_image_patch(&file.path)
                    }),
                    |view, patch| {
                        view.child(self.text_preview(tree, index, patch, scroll, window, cx))
                    },
                )
                .into_any_element(),
            Preview::Ready(Ok(FilePreview::Text(patch))) => {
                self.text_preview(tree, index, patch, scroll, window, cx)
            }
            Preview::Ready(Err(error)) => notice(error.to_string()).into_any_element(),
        })
    }

    fn text_preview(
        &self,
        tree: &Worktree,
        index: usize,
        patch: &Patch,
        scroll: Option<&ScrollHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if patch.text().is_empty() {
            return notice("No textual changes").into_any_element();
        }
        let tab = self.tab().unwrap();
        let navigation = diff::navigation(patch, tab.split_diff, scroll.cloned(), window, cx);
        let cx = &*cx;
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
            target: change.and_then(|change| ReviewTarget::for_change(&tree.repo, change)),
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
            &navigation,
        )
        .context_menu(move |popup, _, cx| match pressed.take() {
            Some(location) => {
                navigation.preserve_for_menu(&popup.focus_handle(cx));
                menu.build(popup, location, busy)
            }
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

fn file_background(file: &ChangedFile) -> u32 {
    if file.code == '?' { UNTRACKED } else { 0xd8e9f5 }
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

pub(super) fn file_label(file: &ChangedFile) -> String {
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

fn file_identity(file: &ChangedFile) -> Div {
    let status = match file.code {
        'D' => trash_icon(),
        code => div()
            .w(px(17.))
            .flex_shrink_0()
            .text_center()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(0x507dab))
            .child(code.to_string()),
    };
    let path = div().min_w_0().text_ellipsis();
    let path = match &file.old_path {
        Some(old) => path.child(rename_path(&old.to_string_lossy(), &file.path.to_string_lossy())),
        None => path.child(file.path.display().to_string()),
    };
    row().min_w_0().gap_2().child(status).child(path)
}
