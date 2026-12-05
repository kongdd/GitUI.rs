use gitui_rs::{
    chrome::{ChangeSelection::*, DiscardConfirmation},
    git::{Area, Change, ChangedFile},
};

fn change(area: Area, path: &str) -> Change {
    Change {
        area,
        file: ChangedFile {
            path: path.into(),
            code: 'M',
            stats: None,
        },
    }
}

#[test]
fn only_the_same_file_confirms_and_confirmation_is_consumed() {
    let changes = [change(Area::Working, "a"), change(Area::Working, "b")];
    let mut discard = DiscardConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.is_armed(File(0)));
    assert!(discard.press(File(1), &changes).is_none());
    assert!(!discard.is_armed(File(0)));
    assert!(discard.press(File(1), &changes).unwrap() == changes[1..]);
    assert!(!discard.is_armed(File(1)));
    assert!(discard.press(File(1), &changes).is_none());
}

#[test]
fn discard_all_requires_its_own_confirmation_and_keeps_other_areas() {
    let changes = [change(Area::Working, "a"), change(Area::Staged, "a")];
    let all = Group(Area::Working);
    let mut discard = DiscardConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.press(all, &changes).is_none());
    assert!(discard.is_armed(all));
    assert!(discard.press(all, &changes).unwrap() == changes[..1]);
}

#[test]
fn cancellation_requires_two_new_clicks() {
    let changes = [change(Area::Working, "a")];
    let mut discard = DiscardConfirmation::default();
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.cancel());
    assert!(!discard.is_armed(File(0)));
    assert!(discard.press(File(0), &changes).is_none());
    assert!(discard.press(File(0), &changes).is_some());
}

#[test]
fn unavailable_targets_never_arm() {
    let changes = [
        change(Area::Staged, "staged"),
        change(Area::Untracked, "untracked"),
        change(Area::Conflicted, "conflicted"),
    ];
    let mut discard = DiscardConfirmation::default();
    for target in (0..=changes.len()).map(File).chain(Area::ALL.map(Group)) {
        assert!(discard.press(target, &changes).is_none());
        assert!(!discard.is_armed(target));
    }
}
