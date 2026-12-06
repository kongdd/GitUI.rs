use gitui_rs::{
    git::{Area, ChangedFile},
    patch::{Preview, path_change_spans},
    ui::repo_name,
};
use gpui::{
    AnyElement, Context, Div, FontWeight, HighlightStyle, Stateful, StyledText, div, prelude::*,
    px, rgb,
};

use super::{
    ChangeSelection, HOVER, MUTED, PAPER, UNTRACKED, Workspace, Worktree, column, diff, disclosure,
    line_counts, notice, row, scroll,
};

pub(super) const EXPAND_CONTROL_HEIGHT: f32 = 29.;
const RENAME_ARROW: &str = " → ";

impl Workspace {
    pub(super) fn focused_file(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let (file, _) = tree.file(index);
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
            .child(scroll(("focused-file", index)).children(self.patch_preview(tree, index, cx)))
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
            Preview::Ready(Ok(patch)) if !patch.text().is_empty() => {
                diff::view(patch, self.tabs[self.active].split_diff).into_any_element()
            }
            Preview::Ready(Ok(_)) => notice("No textual changes").into_any_element(),
            Preview::Ready(Err(error)) => notice(error.to_string()).into_any_element(),
        })
    }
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
