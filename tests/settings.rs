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
