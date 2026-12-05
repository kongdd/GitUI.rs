use gitui_rs::settings::Settings;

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
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }
}

#[test]
fn missing_sidebar_settings_use_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"commits_width": 385}"#).unwrap();

    assert_eq!(
        Settings::load(&path).unwrap(),
        Settings {
            commits_width: 385.,
            show_locations: true,
            ..Settings::default()
        }
    );
}
