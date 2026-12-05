use std::path::Path;

use chrono::DateTime;
use gitui_rs::chrome::{
    FileDirection::*, Sidebar, display_path, history_time, pinned_file_top, step_detail_file,
    tab_after_close,
};

#[test]
fn history_dates_use_the_viewers_calendar_day() {
    let parse = |value| DateTime::parse_from_rfc3339(value).unwrap();
    let now = parse("2026-12-06T09:31:00+08:00");
    assert_eq!(history_time(parse("2026-12-05T18:24:59Z"), &now), "02:24");
    assert_eq!(
        history_time(parse("2026-12-05T15:59:00Z"), &now),
        "Dec 5, 23:59"
    );
    assert_eq!(
        history_time(parse("2025-12-06T07:05:00+08:00"), &now),
        "Dec 6, 07:05"
    );
}

#[test]
fn sidebar_widths_leave_room_for_detail() {
    assert_eq!(Sidebar::Locations.fit_width(158., 1280.), 158.);
    assert_eq!(Sidebar::Commits.fit_width(324., 1280.), 324.);
    assert_eq!(Sidebar::Locations.fit_width(0., 800.), 120.);
    assert_eq!(Sidebar::Commits.fit_width(0., 800.), 200.);
    let locations = Sidebar::Locations.fit_width(500., 800.);
    let commits = Sidebar::Commits.fit_width(500., 800.);
    assert_eq!(800. - locations - commits, 280.);
}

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
fn file_header_is_pinned_below_its_group_and_pushed_out_by_the_next_file() {
    let pin = 35.;
    let height = 36.;
    assert_eq!(pinned_file_top(40., 140., pin, height), None);
    assert_eq!(pinned_file_top(35., 140., pin, height), None);
    assert_eq!(pinned_file_top(10., 140., pin, height), Some(35.));
    assert_eq!(pinned_file_top(-40., 60., pin, height), Some(24.));
    assert_eq!(pinned_file_top(-65., 35., pin, height), None);
    assert_eq!(pinned_file_top(34., 134., pin, height), Some(35.));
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
