use gitui_rs::{
    repository_app::{AppEdit, AppPlacement},
    settings::{CiScope, Settings, parse_file_row_height, parse_tree_indent},
};

#[test]
fn svg_code_defaults_to_visible_and_can_be_hidden_independently() {
    let mut settings: Settings = serde_json::from_str("{}").unwrap();
    assert!(settings.show_image_patch("logo.svg".as_ref()));

    settings.show_svg_code = false;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    settings.save(&path).unwrap();
    let settings = Settings::load(&path).unwrap();
    assert!(!settings.show_image_patch("LOGO.SVG".as_ref()));
    assert!(settings.show_image_patch("logo.png".as_ref()));
}

#[test]
fn excludes_svg_line_stats_by_default_and_persists_the_setting() {
    use gitui_rs::git::{ChangedFile, LineStats};

    let file = |path: &str| ChangedFile {
        path: path.into(),
        old_path: None,
        code: 'M',
        stats: Some(LineStats { additions: 3, deletions: 1 }),
    };
    let stats = Some(LineStats { additions: 3, deletions: 1 });
    let mut settings = Settings::default();
    assert!(!settings.count_svg_lines);
    assert_eq!(settings.line_stats(&file("logo.svg")), None);
    assert_eq!(settings.line_stats(&file("LOGO.SVG")), None);
    assert_eq!(settings.line_stats(&file("src/main.rs")), stats);
    assert_eq!(settings.total_lines([&file("logo.svg"), &file("src/main.rs")]), stats);

    settings.count_svg_lines = true;
    assert_eq!(settings.line_stats(&file("logo.svg")), stats);
    assert_eq!(
        settings.total_lines([&file("logo.svg"), &file("src/main.rs")]),
        Some(LineStats { additions: 6, deletions: 2 })
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), settings);
}

#[test]
fn remembers_sidebar_widths_and_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gitui/settings.json");
    assert!(Settings::load(&path).unwrap().show_locations);

    for show_locations in [false, true] {
        let settings = Settings {
            locations_width: 212.,
            commits_width: 385.,
            show_locations,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }
}

#[test]
fn file_row_height_defaults_validates_and_persists() {
    let mut settings: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(settings.file_row_height(), 22.);
    assert_eq!(parse_file_row_height(" 20 ").unwrap(), 20);
    assert_eq!(parse_file_row_height("48").unwrap(), 48);
    for value in ["19", "49", "22.5", ""] {
        assert!(parse_file_row_height(value).is_err());
    }
    settings.file_row_height = 0;
    assert_eq!(settings.file_row_height(), 20.);
    settings.file_row_height = 28;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap().file_row_height(), 28.);
}

#[test]
fn file_tree_indent_defaults_validates_and_persists() {
    let mut settings = Settings::default();
    assert_eq!(settings.file_tree_indent, 16);
    assert_eq!(settings.tree_indent(), 16.);
    assert_eq!(parse_tree_indent(" 24 ").unwrap(), 24);
    assert!(parse_tree_indent("3").is_err());
    assert!(parse_tree_indent("33").is_err());
    assert!(parse_tree_indent("").is_err());
    settings.file_tree_indent = 100;
    assert_eq!(settings.tree_indent(), 32.);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    settings.file_tree_indent = 20;
    settings.save(&path).unwrap();
    let loaded = Settings::load(&path).unwrap();
    assert_eq!(loaded.file_tree_indent, 20);
    assert_eq!(loaded.tree_indent(), 20.);
}

#[test]
fn remembers_application_order_and_placement_even_when_all_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    let apps = &mut settings.repository_apps;
    assert!(apps.reorder("dev.zed.Zed", "com.microsoft.VSCode"));
    apps.edit("dev.zed.Zed", AppEdit::Place(AppPlacement::Menu));
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), settings);

    while let Some(app) = settings.repository_apps.all().first() {
        let id = app.bundle_id.clone();
        settings.repository_apps.edit(&id, AppEdit::Remove);
    }
    settings.save(&path).unwrap();
    assert!(Settings::load(&path).unwrap().repository_apps.all().is_empty());
}

#[test]
fn remembers_ci_scope_and_defaults_to_twenty_commits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    assert_eq!(Settings::load(&path).unwrap().ci_scope, CiScope::Commits20);
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(Settings::load(&path).unwrap().ci_scope, CiScope::Commits20);

    for ci_scope in CiScope::ALL {
        Settings { ci_scope, ..Settings::default() }.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().ci_scope, ci_scope);
    }
}

#[test]
fn remembers_custom_ssh_refresh_and_defaults_to_one_minute() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(
        Settings::load(&path).unwrap().ssh_refresh_interval(),
        Some(Duration::from_secs(60))
    );

    for seconds in [0, 73, 120] {
        Settings { ssh_refresh_seconds: seconds, ..Settings::default() }.save(&path).unwrap();
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings.ssh_refresh_seconds, seconds);
        assert_eq!(
            settings.ssh_refresh_interval(),
            (seconds > 0).then(|| Duration::from_secs(seconds.into()))
        );
    }
}

#[test]
fn missing_settings_use_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"commits_width": 385}"#).unwrap();

    assert_eq!(
        Settings::load(&path).unwrap(),
        Settings { commits_width: 385., show_locations: true, ..Settings::default() }
    );
}
