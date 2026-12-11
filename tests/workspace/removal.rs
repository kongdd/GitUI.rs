use std::{fs, path::Path};

use gitui_rs::{git::Area, ui::ChangeSelection};
use tempfile::tempdir;

use super::tests::{inspect, open_workspace, repository, update};

#[test]
fn delete_confirmation_rejects_edits_made_between_clicks() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let file = repo.join("new.txt");
    fs::write(&file, "first version").unwrap();
    let (_, mut window) = open_workspace(dir.path(), vec![repo]);
    let selection = ChangeSelection::Group(Area::Untracked);
    update(&mut window, |this, window, cx| this.press_removal(selection, window, cx));
    assert!(inspect(&window, |this, _| this.removal.is_armed(selection)));
    fs::write(&file, "new version").unwrap();
    update(&mut window, |this, window, cx| this.press_removal(selection, window, cx));
    assert_eq!(fs::read(&file).unwrap(), b"new version");
    inspect(&window, |this, _| {
        assert!(!this.removal.is_armed(selection));
        assert!(this.tab().unwrap().failures[0].output.contains("Files changed"));
    });
}

#[test]
fn refreshes_the_changes_list_and_reports_paths_after_partial_removal() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["a.txt", "b.txt"] {
        fs::write(repo.join(name), name).unwrap();
    }
    let (_, mut window) = open_workspace(dir.path(), vec![repo]);
    let backup = dir.path().join("backup");
    update(&mut window, move |this, window, cx| {
        let selection = ChangeSelection::Group(Area::Untracked);
        let changes = selection.files(&this.tree().unwrap().catalog.status.changes);
        this.mutate_worktree("Delete untracked files", window, cx, move |repo| {
            repo.prepare_delete(&changes)?.apply(|path| {
                anyhow::ensure!(path.ends_with("a.txt"), "Trash unavailable");
                fs::rename(path, &backup)?;
                Ok(())
            })
        });
    });
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let [remaining] = tab.tree.catalog.status.changes.as_slice() else {
            panic!("expected one remaining file")
        };
        assert_eq!(remaining.file.path, Path::new("b.txt"));
        let failure = &tab.failures[0].output;
        assert!(failure.contains("Completed 1 before failure: \"a.txt\""));
        assert!(failure.contains("Trash unavailable"));
    });
}
