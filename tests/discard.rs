use gitui_rs::{
    git::{Area, Change, ChangedFile, RemovalAction},
    ui::{ChangeSelection::*, RemovalConfirmation},
};

fn change(area: Area, path: &str) -> Change {
    Change { area, file: ChangedFile { path: path.into(), old_path: None, code: 'M', stats: None } }
}

#[test]
fn confirmation_consumes_only_the_plan_for_the_armed_selection() {
    let mut confirm = RemovalConfirmation::default();
    confirm.arm(File(0), "old snapshot");
    assert!(confirm.is_armed(File(0)));
    assert_eq!(confirm.take(File(1)), None);
    assert!(!confirm.is_armed(File(0)));
    confirm.arm(File(1), "new snapshot");
    assert_eq!(confirm.take(File(1)), Some("new snapshot"));
    assert_eq!(confirm.take(File(1)), None);
}

#[test]
fn canceled_preparation_cannot_arm_a_discard() {
    let mut confirm = RemovalConfirmation::default();
    confirm.prepare(File(0));
    assert!(!confirm.is_armed(File(0)));
    assert!(confirm.cancel());
    confirm.complete(File(0), "canceled snapshot");
    assert_eq!(confirm.take(File(0)), None);

    confirm.prepare(File(0));
    confirm.complete(File(0), "new snapshot");
    assert_eq!(confirm.take(File(0)), Some("new snapshot"));
}

#[test]
fn group_confirmation_does_not_authorize_a_single_file_or_survive_cancellation() {
    let mut confirm = RemovalConfirmation::default();
    for area in [Area::Working, Area::Untracked] {
        confirm.arm(Group(area), ());
        assert_eq!(confirm.take(File(0)), None);
        confirm.arm(Group(area), ());
        assert!(confirm.cancel());
        assert_eq!(confirm.take(Group(area)), None);
    }
}

#[test]
fn removal_only_selects_changes_in_the_requested_area() {
    let changes = [
        change(Area::Working, "a"),
        change(Area::Staged, "a"),
        change(Area::Untracked, "b"),
        change(Area::Conflicted, "c"),
    ];
    for (area, action, i) in
        [(Area::Working, RemovalAction::Discard, 0), (Area::Untracked, RemovalAction::Delete, 2)]
    {
        for target in [Group(area), File(i)] {
            let (actual, files) = target.removal(&changes).unwrap();
            assert_eq!(actual, action);
            assert!(files == changes[i..=i]);
        }
    }
    for target in [File(1), File(3), File(4), Group(Area::Conflicted), Group(Area::Staged)] {
        assert!(target.removal(&changes).is_none());
    }
}
