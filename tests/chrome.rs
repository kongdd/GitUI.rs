use std::path::Path;

use gitui_rs::chrome::{FileDirection::*, display_path, step_detail_file, tab_after_close};

#[test]
fn title_abbreviates_only_the_home_directory() {
    let home = Some(Path::new("/Users/me"));
    assert_eq!(display_path(Path::new("/Users/me"), home), "~");
    assert_eq!(
        display_path(Path::new("/Users/me/My Repo"), home),
        "~/My Repo"
    );
    assert_eq!(
        display_path(Path::new("/Users/member/Repo"), home),
        "/Users/member/Repo"
    );
}

#[test]
fn closing_a_tab_keeps_the_current_tab_or_selects_a_neighbour() {
    assert_eq!(tab_after_close(2, 0, 3), 1);
    assert_eq!(tab_after_close(0, 1, 2), 0);
    assert_eq!(tab_after_close(1, 1, 2), 1);
    assert_eq!(tab_after_close(2, 2, 2), 1);
    assert_eq!(tab_after_close(0, 0, 0), 0);
}

#[test]
fn arrows_step_between_summary_and_files_without_wrapping() {
    assert_eq!(step_detail_file(None, 0, Next), None);
    assert_eq!(step_detail_file(None, 3, Previous), None);
    assert_eq!(step_detail_file(None, 3, Next), Some(0));
    assert_eq!(step_detail_file(Some(1), 3, Previous), Some(0));
    assert_eq!(step_detail_file(Some(1), 3, Next), Some(2));
    assert_eq!(step_detail_file(Some(0), 3, Previous), None);
    assert_eq!(step_detail_file(Some(2), 3, Next), Some(2));
}
