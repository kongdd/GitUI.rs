use gitui_rs::git::{Area, Change, ChangedFile, RefreshScope};

use super::Refresh;

#[test]
fn unchanged_poll_preserves_removal_confirmation_but_a_path_event_cancels_it() {
    let changes = [Change {
        area: Area::Working,
        file: ChangedFile { path: "draft".into(), old_path: None, code: 'M', stats: None },
    }];
    assert!(!Refresh::LocalPoll.invalidates_removal(&changes, &changes));
    assert!(Refresh::LocalPoll.invalidates_removal(&changes, &[]));

    let event = Refresh::Watch(RefreshScope::Paths([changes[0].file.path.clone()].into()));
    assert!(event.invalidates_removal(&changes, &changes));
}
