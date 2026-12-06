use std::path::Path;

use gitui_rs::{chrome::repo_name, git::Area, patch::Preview};
use gpui::{AnyElement, Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb};
use gpui_component::button::Button;

use super::{
    ChangeSelection, HOVER, MUTED, PAPER, UNTRACKED, Workspace, Worktree, button, column, diff,
    disclosure, line_counts, notice, row, scroll,
};

pub(super) const EXPAND_CONTROL_HEIGHT: f32 = 29.;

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
                    .child(div().flex_1().min_w_0().child(file_path(&file.path)))
                    .when_some(file.stats, |row, stats| row.child(line_counts(stats)))
                    .children(self.markdown_toggle(index, cx))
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
        let path = &file.path;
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
        row()
            .id(("file-header", index))
            .h(px(file_header_height(working)))
            .border_t_1()
            .border_color(rgb(PAPER))
            .block_mouse_except_scroll()
            .flex_shrink_0()
            .px(if working { px(4.) } else { px(8.) })
            .bg(rgb(background))
            .gap_2()
            .child(
                row()
                    .id("show-diff")
                    .role(gpui::Role::Button)
                    .aria_label(if file.code == 'D' {
                        format!("Deleted: {}", path.display())
                    } else {
                        path.to_string_lossy().into_owned()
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
                            label.when(change.is_some(), |label| {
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
                    .child(if working {
                        div().min_w_0().text_ellipsis().child(path.to_string_lossy().into_owned())
                    } else {
                        file_path(path)
                    })
                    .when_some(file.stats, |label, stats| label.child(line_counts(stats)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_file(index, pin, cx))),
            )
            .children(self.markdown_toggle(index, cx))
            .children(self.change_actions(ChangeSelection::File(index), cx))
    }

    fn markdown_toggle(&self, index: usize, cx: &Context<Self>) -> Option<Button> {
        let rendered = self.tab()?.markdown_preview(index)?;
        let (label, description) = if rendered {
            ("Source", "Show Markdown source")
        } else {
            ("Preview", "Show Markdown preview")
        };
        Some(
            button("markdown-preview", label, true).accessibility_label(description).on_click(
                cx.listener(move |this, _, _, cx| this.toggle_markdown_preview(index, cx)),
            ),
        )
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
                let tab = &self.tabs[self.active];
                diff::view(patch, tab.split_diff, tab.markdown_preview(index) == Some(true))
                    .into_any_element()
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

fn file_path(path: &Path) -> Div {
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
