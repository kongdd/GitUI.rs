use gitui_rs::git::{Area, IndexAction, LineStats, RemovalAction};
use gpui::{
    Context, Div, FontWeight, Pixels, Role, Stateful, div, prelude::*, px, rgb, transparent_black,
};
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    tooltip::Tooltip,
};

use super::{Folder, FolderRow, GroupRow, Workspace};
use crate::workspace::view::{
    ChangeSelection, PAPER, Page,
    chrome::{compact_icon_button, icon, outline},
    files::file_label,
    icons, line_count_labels, row,
};

const HOVER: u32 = 0xe8ebee;
const ACTIVE: u32 = 0xcde6ff;
const DOWN: &str = outline!("M3.5 6l4.5 4.5L12.5 6");
const RIGHT: &str = outline!("M6 3l5 5-5 5");
const UNDO: &str = outline!("M6 3.5 2.5 7 6 10.5M2.5 7h6a4 4 0 0 1 4 4v1");
const ACTION_COLOR: u32 = 0x444444;

fn index_icon(action: IndexAction) -> Div {
    let stroke = || div().absolute().bg(rgb(ACTION_COLOR));
    row()
        .relative()
        .size(px(16.))
        .justify_center()
        .child(stroke().w(px(12.)).h(px(1.)))
        .when(action == IndexAction::Stage, |icon| icon.child(stroke().w(px(1.)).h(px(12.))))
}

impl super::FileList {
    fn tree_row(&self, id: &'static str, index: usize, selected: bool) -> Stateful<Div> {
        row()
            .id((id, index))
            .group("tree-row")
            .w_full()
            .h(self.row_height)
            .pr(px(5.))
            .relative()
            .text_size(px(13.))
            .text_color(rgb(0x383a3d))
            .bg(rgb(if selected { ACTIVE } else { PAPER }))
            .hover(|style| style.bg(rgb(HOVER)))
    }
}

fn title(depth: usize, expanded: Option<bool>, indent: f32) -> Stateful<Div> {
    let depth = depth.min(7);
    let guides = depth.saturating_sub(usize::from(expanded.is_none()));
    row()
        .id("tree-title")
        .when(expanded.is_some(), |row| row.role(Role::Button).cursor_pointer())
        .h_full()
        .flex_1()
        .min_w_0()
        .relative()
        .pl(px(4. + indent * depth as f32))
        .gap(px(4.))
        .children((0..guides).map(|level| {
            div()
                .absolute()
                .left(px(12. + indent * level as f32))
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
        let number = |width, label, color| {
            div().font_family("Menlo").w(width).text_right().text_color(rgb(color)).child(label)
        };
        row()
            .flex_shrink_0()
            .w(self.width())
            .text_size(px(11.))
            .whitespace_nowrap()
            .when_some(stats, |row, stats| {
                let [minus, plus] = line_count_labels(stats);
                row.child(number(self.removed, minus, removed))
                    .child(number(self.added, plus, added))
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
    fn action_button(
        &self,
        id: &'static str,
        label: &'static str,
        color: u32,
        cx: &Context<Self>,
    ) -> Button {
        let style = ButtonCustomVariant::new(cx)
            .color(transparent_black())
            .foreground(rgb(color).into())
            .hover(rgb(0xd6dce2).into())
            .active(rgb(0xc4ccd4).into());
        compact_icon_button(id, label, !self.busy).custom(style).rounded(px(3.)).size(px(20.)).p_0()
    }

    fn index_action(&self, area: Area, target: Target, cx: &Context<Self>) -> Option<Button> {
        let action = area.index_action()?;
        let label = match action {
            IndexAction::Stage => "Stage",
            IndexAction::Unstage => "Unstage",
        };
        let button = self.action_button("index", label, ACTION_COLOR, cx).child(index_icon(action));
        Some(button.on_click(cx.listener(move |this, _, window, cx| {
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
        })))
    }

    fn removal_action(
        &self,
        area: Area,
        selection: ChangeSelection,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let action = area.removal_action()?;
        let armed = self.removal.is_armed(selection);
        let label = match (action, armed) {
            (RemovalAction::Discard, false) => "Discard Changes",
            (RemovalAction::Discard, true) => "Confirm Discard Changes",
            (RemovalAction::Delete, false) => "Delete File",
            (RemovalAction::Delete, true) => "Confirm Delete File",
        };
        let color = if armed { 0xb43c3c } else { ACTION_COLOR };
        Some(
            self.action_button("remove-change", label, color, cx)
                .child(icon(UNDO, 16., color))
                .when(armed, |button| {
                    button.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        if this.removal.cancel() {
                            cx.notify();
                        }
                    }))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.press_removal(selection, window, cx);
                })),
        )
    }

    fn tree_row_actions(&self, area: Area, target: Target, cx: &Context<Self>) -> Option<Div> {
        let removal = match &target {
            Target::Selection(selection) => self.removal_action(area, *selection, cx),
            Target::Folder(_) => None,
        };
        let index = self.index_action(area, target, cx)?;
        Some(
            row()
                .absolute()
                .right(self.tab().unwrap().files.columns.width() + px(5.))
                .gap(px(1.))
                .bg(rgb(HOVER))
                .invisible()
                .group_hover("tree-row", |style| style.visible())
                .children(removal)
                .child(index),
        )
    }

    pub(super) fn tree_group(
        &self,
        index: usize,
        group: &GroupRow,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let files = &self.tab().unwrap().files;
        let area = group.area;
        let expanded = !files.layout.collapsed.contains(&Folder::root(area));
        let label = match area {
            None => "Changed Files",
            Some(Area::Working) => "Changes",
            Some(Area::Staged) => "Staged Changes",
            Some(area) => area.title(),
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
            .child(group.count.to_string());
        files
            .tree_row("change-group", index, false)
            .h(files.row_height + px(4.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                title(0, Some(expanded), self.settings.tree_indent())
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_folder(Folder::root(area), cx)
                    })),
            )
            .children(area.and_then(|area| {
                self.tree_row_actions(area, Target::Selection(ChangeSelection::Group(area)), cx)
            }))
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
        let indent = self.settings.tree_indent();
        let name = title(entry.depth + 1, Some(expanded), indent)
            .child(icons::directory(&folder.path, expanded))
            .child(div().truncate().child(entry.label.clone()))
            .tooltip({
                let path = folder.path.display().to_string();
                move |window, cx| Tooltip::new(path.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_folder(target.clone(), cx)));
        let action = folder
            .area
            .and_then(|area| self.tree_row_actions(area, Target::Folder(folder.clone()), cx));
        let dot = div()
            .size(px(5.))
            .rounded_full()
            .bg(rgb(if folder.area == Some(Area::Working) { 0xb6ba99 } else { 0xa4c29f }));
        let files = &self.tab().unwrap().files;
        files
            .tree_row("folder", index, false)
            .child(name)
            .children(action)
            .child(files.columns.render(entry.lines, dot, expanded))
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
        let label = title(depth + 2, None, self.settings.tree_indent())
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
            self.tree_row_actions(change.area, Target::Selection(ChangeSelection::File(index)), cx)
        });
        tab.files
            .tree_row("file-header", index, selected)
            .role(Role::Button)
            .aria_label(path)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.reveal_change(index, window, cx)))
            .child(label)
            .children(action)
            .child(tab.files.columns.render(
                self.settings.line_stats(file),
                marker(file.code),
                false,
            ))
    }
}
