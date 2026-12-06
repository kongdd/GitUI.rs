use gitui_rs::{
    git::{Area, Change, ChangedFile, RemovalAction},
    ui::{ChangeSelection::*, RemovalConfirmation},
};

fn change(area: Area, path: &str) -> Change {
    Change { area, file: ChangedFile { path: path.into(), old_path: None, code: 'M', stats: None } }
}

#[test]
fn only_the_same_file_confirms_and_confirmation_is_consumed() {
    let changes = [change(Area::Working, "a"), change(Area::Working, "b")];
    let mut discard = RemovalConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.is_armed(File(0)));
    assert!(discard.press(File(1), &changes).is_none());
    assert!(!discard.is_armed(File(0)));
    let (action, files) = discard.press(File(1), &changes).unwrap();
    assert_eq!(action, RemovalAction::Discard);
    assert!(files == changes[1..]);
    assert!(!discard.is_armed(File(1)));
    assert!(discard.press(File(1), &changes).is_none());
}

#[test]
fn discard_all_requires_its_own_confirmation_and_keeps_other_areas() {
    let changes = [change(Area::Working, "a"), change(Area::Staged, "a")];
    let all = Group(Area::Working);
    let mut discard = RemovalConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.press(all, &changes).is_none());
    assert!(discard.is_armed(all));
    let (action, files) = discard.press(all, &changes).unwrap();
    assert_eq!(action, RemovalAction::Discard);
    assert!(files == changes[..1]);
}

#[test]
fn cancellation_requires_two_new_clicks() {
    let changes = [change(Area::Untracked, "a")];
    let mut discard = RemovalConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.cancel());
    assert!(!discard.is_armed(File(0)));
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.press(File(0), &changes).is_some());
}

#[test]
fn delete_and_delete_all_require_separate_confirmations() {
    let changes = [
        change(Area::Untracked, "a"),
        change(Area::Untracked, "b"),
        change(Area::Working, "tracked"),
    ];
    let mut confirmation = RemovalConfirmation::default();
    let all = Group(Area::Untracked);
    assert!(confirmation.press(File(0), &changes).is_none());
    assert!(confirmation.press(all, &changes).is_none());
    assert!(!confirmation.is_armed(File(0)));
    assert!(confirmation.is_armed(all));
    let (action, files) = confirmation.press(all, &changes).unwrap();
    assert_eq!(action, RemovalAction::Delete);
    assert!(files == changes[..2]);
    assert!(confirmation.press(File(0), &changes).is_none());
    let (action, files) = confirmation.press(File(0), &changes).unwrap();
    assert_eq!(action, RemovalAction::Delete);
    assert!(files == changes[..1]);
}

#[test]
fn unavailable_targets_never_arm() {
    let changes = [change(Area::Staged, "staged"), change(Area::Conflicted, "conflicted")];
    let mut discard = RemovalConfirmation::default();
    for target in (0..=changes.len()).map(File).chain(Area::ALL.map(Group)) {
        assert!(discard.press(target, &changes).is_none());
        assert!(!discard.is_armed(target));
    }
}
