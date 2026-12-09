use std::{fs, sync::Arc};

use gitui_rs::{
    git::{Area, HunkAction},
    patch::Preview,
};
use gpui::{ListOffset, px};
use tempfile::tempdir;

use crate::workspace::{
    HunkTarget, Tab,
    tests::{commit_file, inspect, open_workspace, repository, update},
};

fn first_hunk(tab: &Tab) -> Arc<HunkTarget> {
    let Some(Preview::Ready(Ok(patch))) = tab.tree.previews.get(0) else { panic!("no patch") };
    Arc::new(HunkTarget {
        tab: tab.message.entity_id(),
        change: tab.tree.catalog.status.changes[0].clone(),
        patch: patch.snapshot().unwrap().clone(),
        header: patch.text().lines().find(|line| line.starts_with("@@ ")).unwrap().into(),
    })
}

#[test]
fn staging_a_hunk_preserves_the_scroll_anchor_and_other_previews() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let base: String = (1..=28).map(|n| format!("line {n}\n")).collect();
    commit_file(&repo, &base, "base");
    let edited = base.replace("line 4\n", "stage me\n").replace("line 22\n", "keep me\n");
    fs::write(repo.join("file.txt"), edited).unwrap();
    fs::write(repo.join("other.txt"), "other preview\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let graph = inspect(&window, |this, _| this.tree().unwrap().catalog.graph.clone());

    update(&mut window, |this, window, cx| {
        this.watch.take();
        this.show_detail_file(Some(0), window, cx);
        let tab = this.tab_mut().unwrap();
        for index in 0..2 {
            tab.tree.previews.expand(index);
            let patch = tab.tree.patch_job(index)();
            tab.finish_preview(index, patch);
        }
        let target = first_hunk(tab);
        tab.summary
            .state
            .scroll_to(ListOffset { item_ix: tab.summary.file_rows[0], offset_in_item: px(18.) });
        this.edit_hunk(HunkAction::Stage, target, window, cx);
        assert!(this.pending_stage.as_ref().unwrap().hunk().is_some());
        assert!(this.toolbar_status().is_none());
    });
    app.run_until_parked();

    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let tree = &tab.tree;
        assert!(Arc::ptr_eq(&graph, &tree.catalog.graph));
        let index = |area| {
            tree.catalog.status.changes.iter().position(|change| change.area == area).unwrap()
        };
        let working = index(Area::Working);
        assert_eq!(
            tree.catalog.status.changes[index(Area::Staged)].file.path.to_str(),
            Some("file.txt")
        );
        assert_eq!(tree.detail_file, Some(working));
        assert_eq!(
            tab.summary.state.logical_scroll_top(),
            ListOffset { item_ix: tab.summary.file_rows[working], offset_in_item: px(18.) }
        );
        let ready = |index| match tree.previews.get(index) {
            Some(Preview::Ready(Ok(patch))) => patch.text(),
            _ => panic!("preview {index} was not ready"),
        };
        assert!(ready(working).contains("+keep me"));
        assert!(!ready(working).contains("+stage me"));
        assert!(ready(index(Area::Untracked)).contains("+other preview"));
    });
}

#[test]
fn stage_all_moves_the_files_before_the_index_write_finishes() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["first.txt", "second.txt"] {
        fs::write(repo.join(name), "new file\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let staged = |this: &crate::workspace::Workspace| {
        this.tree().unwrap().catalog.status.pending_stats().staged.files
    };
    update(&mut window, |this, window, cx| {
        let changes = this.tree().unwrap().catalog.status.changes.clone();
        this.change_index(changes, window, cx);
        assert_eq!(staged(this), 2);
        assert!(this.pending_stage.is_some());
        assert_eq!(this.toolbar_status(), Some("Saving…"));
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.pending_stage.is_none());
        assert!(this.toolbar_status().is_none());
        assert_eq!(staged(this), 2);
    });

    update(&mut window, |this, window, cx| {
        let changes = this.tree().unwrap().catalog.status.changes.clone();
        this.change_index(changes, window, cx);
        assert!(this.pending_stage.is_none());
        assert_eq!(this.toolbar_status(), Some("Saving…"));
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.toolbar_status().is_none());
        assert_eq!(staged(this), 0);
    });
}

#[test]
fn a_failed_index_write_restores_the_original_hunk() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    fs::write(repo.join("file.txt"), "not staged\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();
    fs::write(repo.join(".git/index.lock"), "").unwrap();

    update(&mut window, |this, window, cx| {
        this.watch.take();
        let tab = this.tab_mut().unwrap();
        tab.tree.previews.expand(0);
        let patch = tab.tree.patch_job(0)();
        tab.finish_preview(0, patch);
        let target = first_hunk(tab);
        this.edit_hunk(HunkAction::Stage, target, window, cx);
        assert!(this.pending_stage.as_ref().unwrap().hunk().is_none());
        assert_eq!(this.tree().unwrap().catalog.status.changes[0].area, Area::Staged);
    });
    app.run_until_parked();

    inspect(&window, |this, _| {
        assert!(this.pending_stage.is_none());
        assert!(this.error.as_deref().unwrap().contains("index.lock"));
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.catalog.status.changes[0].area, Area::Working);
        assert!(first_hunk(tab).patch.contains("+not staged"));
    });
}
