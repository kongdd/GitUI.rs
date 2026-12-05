use gitui_rs::patch::{Preview, Previews};

#[test]
fn expand_all_preserves_loaded_diffs_and_leaves_other_files_pending() {
    let mut previews = Previews::default();
    previews.expand(0);
    assert!(previews.finish(0, Ok("patch".into())));
    assert!(!previews.all_expanded(10_000));

    previews.toggle_all(10_000);
    assert!(previews.all_expanded(10_000));
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "patch"));
    assert!(matches!(previews.get(9_999), Some(Preview::Loading)));

    previews.toggle(0);
    assert!(previews.get(0).is_none());
    assert!(!previews.all_expanded(10_000));
    previews.toggle_all(10_000);
    assert!(matches!(previews.get(0), Some(Preview::Loading)));
}

#[test]
fn collapse_all_discards_ready_and_late_diffs() {
    let mut previews = Previews::default();
    previews.toggle_all(0);
    assert!(!previews.all_expanded(0));
    assert!(previews.get(0).is_none());

    previews.expand(0);
    previews.expand(1);
    assert!(previews.all_expanded(2));
    assert!(previews.finish(0, Ok("patch".into())));
    previews.toggle_all(2);

    assert!(previews.get(0).is_none());
    assert!(!previews.finish(1, Ok("late patch".into())));
    previews.toggle_all(2);
    assert!(matches!(previews.get(0), Some(Preview::Loading)));
    assert!(matches!(previews.get(1), Some(Preview::Loading)));
}
