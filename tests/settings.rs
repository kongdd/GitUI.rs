use gitui_rs::{
    repository_app::{AppEdit, AppPlacement},
    settings::{CiScope, Settings},
};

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
fn remembers_ci_scope_and_defaults_older_settings_to_24_hours() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(Settings::load(&path).unwrap().ci_scope, CiScope::Hours24);

    for ci_scope in CiScope::ALL {
        Settings { ci_scope, ..Settings::default() }.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().ci_scope, ci_scope);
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
