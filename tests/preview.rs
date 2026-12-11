use gitui_rs::patch::{Preview, Previews};

#[test]
fn expand_all_preserves_loaded_diffs_and_leaves_other_files_pending() {
    let mut previews = Previews::<String>::default();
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
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "patch"));
    assert!(!previews.needs_load(0));
}

#[test]
fn toggling_a_group_leaves_other_previews_unchanged() {
    let mut previews = Previews::<String>::default();
    previews.expand(1);
    previews.finish(1, Ok("other group".into()));
    previews.toggle_group(&[0, 2]);
    assert!(previews.all_expanded_in(&[0, 2]));
    previews.finish(0, Ok("patch".into()));
    previews.toggle_group(&[0, 2]);
    assert!(!previews.all_expanded_in(&[0, 2]));
    assert!(previews.get(0).is_none());
    assert!(previews.get(2).is_none());
    assert!(matches!(previews.get(1), Some(Preview::Ready(Ok(_)))));
    assert!(previews.invalidate(|index| index == 0));
    previews.toggle_group(&[0, 2]);
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "patch"));
    assert!(previews.needs_load(0));
    assert!(!previews.needs_load(1));
}

#[test]
fn remap_preserves_expansion_and_loaded_diffs_by_file() {
    let mut previews = Previews::<String>::default();
    previews.toggle_all(3);
    previews.toggle(1);
    previews.finish(0, Ok("old diff".into()));

    previews.remap(&[Some(1), None, Some(0)]);
    assert!(previews.get(0).is_none());
    assert!(matches!(previews.get(1), Some(Preview::Loading)));
    assert!(matches!(previews.get(2), Some(Preview::Ready(Ok(patch))) if patch == "old diff"));
    assert!(!previews.needs_load(2));
}

#[test]
fn invalidation_keeps_old_diff_visible_and_reloads_only_the_dirty_file() {
    let mut previews = Previews::<String>::default();
    previews.toggle_all(2);
    previews.finish(0, Ok("old diff".into()));
    previews.finish(1, Ok("untouched".into()));

    assert!(!previews.invalidate(|_| false));
    assert!(previews.invalidate(|index| index == 0));
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "old diff"));
    assert!(previews.needs_load(0));
    assert!(!previews.needs_load(1));

    assert!(!previews.finish(0, Ok("old diff".into())));
    assert!(!previews.needs_load(0));
    assert!(previews.invalidate(|index| index == 0));
    assert!(previews.finish(0, Ok("new diff".into())));
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "new diff"));
    assert!(matches!(previews.get(1), Some(Preview::Ready(Ok(patch))) if patch == "untouched"));
}

#[test]
fn collapse_all_caches_ready_and_in_flight_diffs() {
    let mut previews = Previews::<String>::default();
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
    assert!(matches!(previews.get(0), Some(Preview::Ready(Ok(patch))) if patch == "patch"));
    assert!(matches!(previews.get(1), Some(Preview::Ready(Ok(patch))) if patch == "late patch"));
    assert!(!previews.needs_load(0));
    assert!(!previews.needs_load(1));
}
