use gitui_rs::git::{Area, ChangeGroup, IndexAction, LineStats};
use gpui::{Context, Div, FontWeight, Pixels, Role, Stateful, div, prelude::*, px, rgb};
use gpui_component::{button::ButtonVariants, tooltip::Tooltip};

use super::{Folder, FolderRow, Workspace};
use crate::workspace::view::{
    ChangeSelection, PAPER, Page,
    chrome::{compact_button, icon, outline},
    files::file_label,
    icons, row,
};

pub(super) const HEIGHT: f32 = 22.;
const INDENT: f32 = 10.;
const HOVER: u32 = 0xe8ebee;
const ACTIVE: u32 = 0xcde6ff;
const DOWN: &str = outline!("M3.5 6l4.5 4.5L12.5 6");
const RIGHT: &str = outline!("M6 3l5 5-5 5");

fn tree_row(id: &'static str, index: usize, selected: bool) -> Stateful<Div> {
    row()
        .id((id, index))
        .group("tree-row")
        .w_full()
        .h(px(HEIGHT))
        .pr(px(5.))
        .relative()
        .text_size(px(13.))
        .text_color(rgb(0x383a3d))
        .bg(rgb(if selected { ACTIVE } else { PAPER }))
        .hover(|style| style.bg(rgb(if selected { ACTIVE } else { HOVER })))
}

fn title(depth: usize, expanded: Option<bool>) -> Stateful<Div> {
    let depth = depth.min(7);
    let guides = depth.saturating_sub(usize::from(expanded.is_none()));
    row()
        .id("tree-title")
        .when(expanded.is_some(), |row| row.role(Role::Button).cursor_pointer())
        .h_full()
        .flex_1()
        .min_w_0()
        .relative()
        .pl(px(4. + INDENT * depth as f32))
        .gap(px(4.))
        .children((0..guides).map(|level| {
            div()
                .absolute()
                .left(px(12. + INDENT * level as f32))
                .h_full()
                .w(px(1.))
                .group_hover("files-pane", |style| style.bg(rgb(0xdde0e3)))
        }))
        .when_some(expanded, |row, open| {
            row.aria_expanded(open).child(icon(if open { DOWN } else { RIGHT }, 16., 0x686e74))
        })
}

#[derive(Default, Clone, Copy)]
pub(super) struct Columns {
    added: Pixels,
    removed: Pixels,
    status: Pixels,
}

impl Columns {
    pub fn include(&mut self, lines: Option<LineStats>, files: usize) {
        let digits = |n: usize| (n.max(1).ilog10() + 1) as f32;
        let lines = lines.unwrap_or_default();
        self.added = self.added.max(px(12. + 7. * digits(lines.additions)));
        self.removed = self.removed.max(px(13. + 7. * digits(lines.deletions)));
        self.status = self.status.max(px(12. + 6. * digits(files)));
    }

    pub fn width(self) -> Pixels {
        self.added + self.removed + px(6.) + self.status
    }

    fn render(self, stats: Option<LineStats>, status: Div, subdued: bool) -> Div {
        let (added, removed) = if subdued { (0x657d70, 0x90706e) } else { (0x387552, 0xa34b48) };
        let number = |width, label: String, color| {
            div().font_family("Menlo").w(width).text_right().text_color(rgb(color)).child(label)
        };
        row()
            .flex_shrink_0()
            .w(self.width())
            .text_size(px(11.))
            .whitespace_nowrap()
            .when_some(stats, |row, stats| {
                row.child(number(self.added, format!("+{}", stats.additions), added)).child(number(
                    self.removed,
                    format!("−{}", stats.deletions),
                    removed,
                ))
            })
            .child(row().ml_auto().w(self.status).justify_center().child(status))
    }
}

fn status_color(code: char) -> u32 {
    match code {
        'A' | '?' => 0x287242,
        'D' | '!' | 'U' => 0xa83535,
        'M' | 'T' => 0x805b1b,
        'R' | 'C' => 0x23678a,
        _ => 0x383a3d,
    }
}

fn marker(code: char) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.))
        .text_color(rgb(status_color(code)))
        .child(code.to_string())
}

enum Target {
    Selection(ChangeSelection),
    Folder(Folder),
}

impl Workspace {
    fn index_action(&self, area: Area, target: Target, cx: &Context<Self>) -> Option<Div> {
        let (label, asset) = match area.index_action()? {
            IndexAction::Stage => ("Stage", outline!("M2 8h12M8 2v12")),
            IndexAction::Unstage => ("Unstage", outline!("M2 8h12")),
        };
        let button = compact_button("index", label, !self.busy)
            .ghost()
            .size(px(20.))
            .p_0()
            .child(icon(asset, 16., 0x555555))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let Some(tree) = this.tree().filter(|tree| tree.page == Page::Working) else {
                    return;
                };
                let changes = &tree.catalog.status.changes;
                let files = match &target {
                    Target::Selection(selection) => selection.files(changes),
                    Target::Folder(folder) => folder.changes(changes),
                };
                this.change_index(files, window, cx);
            }));
        Some(
            row()
                .absolute()
                .right(self.tab().unwrap().files.columns.width() + px(5.))
                .invisible()
                .group_hover("tree-row", |style| style.visible())
                .child(button),
        )
    }

    pub(super) fn tree_group(
        &self,
        index: usize,
        group: &ChangeGroup,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let files = &self.tab().unwrap().files;
        let area = group.area;
        let expanded = !files.layout.group_collapsed(area);
        let label = match area {
            Area::Working => "Changes",
            Area::Staged => "Staged Changes",
            _ => area.title(),
        };
        let count = div()
            .rounded_full()
            .bg(rgb(0xdde3e9))
            .text_color(rgb(0x374151))
            .px(px(5.))
            .min_w(px(16.))
            .text_center()
            .text_size(px(11.))
            .line_height(px(16.))
            .child(group.indices.len().to_string());
        tree_row("change-group", index, false)
            .child(
                title(0, Some(expanded))
                    .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_folder(Folder::root(area), cx)
                    })),
            )
            .children(self.index_action(area, Target::Selection(ChangeSelection::Group(area)), cx))
            .child(files.columns.render(group.lines, count, false))
    }

    pub(super) fn folder_row(
        &self,
        index: usize,
        entry: &FolderRow,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let folder = &entry.folder;
        let expanded = !entry.collapsed;
        let target = folder.clone();
        let name = title(entry.depth + usize::from(folder.area.is_some()), Some(expanded))
            .child(icons::directory(&folder.path, expanded))
            .child(div().truncate().child(entry.label.clone()))
            .tooltip({
                let path = folder.path.display().to_string();
                move |window, cx| Tooltip::new(path.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_folder(target.clone(), cx)));
        let action = folder
            .area
            .and_then(|area| self.index_action(area, Target::Folder(folder.clone()), cx));
        let dot = div()
            .size(px(5.))
            .rounded_full()
            .bg(rgb(if folder.area == Some(Area::Working) { 0xb6ba99 } else { 0xa4c29f }));
        tree_row("folder", index, false)
            .child(name)
            .children(action.map(|button| button.bg(rgb(HOVER))))
            .child(self.tab().unwrap().files.columns.render(entry.lines, dot, expanded))
    }

    pub(super) fn tree_file(
        &self,
        index: usize,
        depth: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let tab = self.tab().unwrap();
        let (file, change) = tab.tree.file(index);
        let path = file_label(file);
        let name = file.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let parent =
            file.path.parent().filter(|dir| !tab.files.tree_view() && !dir.as_os_str().is_empty());
        let selected = tab.tree.detail_file.or(tab.tree.file_selection.active()) == Some(index);
        let label = title(depth + 1 + usize::from(change.is_some()), None)
            .child(icons::file(&file.path))
            .child(div().min_w_0().truncate().text_color(rgb(status_color(file.code))).child(name))
            .when_some(parent, |row, dir| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(0x73777c))
                        .child(dir.display().to_string()),
                )
            })
            .tooltip({
                let path = path.clone();
                move |window, cx| Tooltip::new(path.clone()).build(window, cx)
            });
        let action = change.and_then(|change| {
            self.index_action(change.area, Target::Selection(ChangeSelection::File(index)), cx)
        });
        tree_row("file-header", index, selected)
            .role(Role::Button)
            .aria_label(path)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.reveal_change(index, cx)))
            .child(label)
            .children(action.map(|button| button.bg(rgb(if selected { ACTIVE } else { HOVER }))))
            .child(tab.files.columns.render(file.stats, marker(file.code), false))
    }
}
