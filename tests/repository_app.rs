use std::{ffi::OsStr, path::Path, sync::Arc};

use gitui_rs::repository_app::{
    AppEdit, AppPlacement, RepositoryApp, RepositoryApps, ReviewEditor,
};
use gpui::SvgRenderer;

#[test]
fn built_in_apps_open_the_repository_by_bundle_id() {
    let root = Path::new("/Volumes/Network Share/仓库 & docs");
    let apps = RepositoryApps::default();
    for (app, id) in
        apps.all().iter().zip(["com.microsoft.VSCode", "dev.zed.Zed", "com.superlogical.rex"])
    {
        let command = app.open_command(root);
        assert_eq!(command.get_program(), "/usr/bin/open");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [OsStr::new("-b"), OsStr::new(id), OsStr::new("--"), root.as_os_str(),]
        );
    }
}

#[test]
fn review_editors_activate_the_project_before_opening_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("My Editor & Tools");
    let root = Path::new("仓库 & docs");
    let absolute = std::path::absolute(root).unwrap();
    let file = Path::new("src/my & file.rs");
    let mut location = absolute.join(file).into_os_string();
    location.push(":42:1");
    #[cfg(windows)]
    let (code, zed) = ("Code.exe", "bin/zed.exe");
    #[cfg(not(windows))]
    let (code, zed) = ("Contents/Resources/app/bin/code", "Contents/MacOS/cli");
    #[cfg(windows)]
    for name in [code, zed, "Zed.exe", "resources/app/out/cli.js"] {
        install_file(&install, name, b"");
    }
    for (editor, exe, flags) in [
        (ReviewEditor::VsCode, code, &["--reuse-window", "--goto"][..]),
        (ReviewEditor::Zed, zed, &["--existing"][..]),
    ] {
        let commands =
            editor.open_commands(std::slice::from_ref(&install), root, file, 42).unwrap();
        for (cmd, (flags, target)) in
            commands.iter().zip([(&[][..], absolute.as_os_str()), (flags, location.as_os_str())])
        {
            assert_eq!(cmd.get_program(), install.join(exe));
            let mut args = cmd.get_args();
            #[cfg(windows)]
            if editor == ReviewEditor::VsCode {
                assert_eq!(
                    Path::new(args.next().unwrap()),
                    install.join("resources/app/out/cli.js")
                );
                let node = (OsStr::new("ELECTRON_RUN_AS_NODE"), Some(OsStr::new("1")));
                assert!(cmd.get_envs().any(|env| env == node));
            }
            for flag in flags {
                assert_eq!(args.next(), Some(OsStr::new(flag)));
            }
            assert_eq!(args.collect::<Vec<_>>(), [target]);
        }
    }
}

#[test]
fn review_editor_rejects_non_relative_files_and_zero_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let editor = ReviewEditor::VsCode;
    for file in [root.join("file.rs"), "../file.rs".into(), "".into()] {
        let error = editor.open_commands(&[], root, &file, 1).unwrap_err();
        assert!(error.to_string().contains("repository-relative"));
    }
    let error = editor.open_commands(&[], root, Path::new("file.rs"), 0).unwrap_err();
    assert!(error.to_string().contains("start at 1"));
}

#[cfg(windows)]
fn install_file(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[cfg(windows)]
#[test]
fn windows_code_uses_the_active_commit_for_drive_and_unc_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let install = tmp.path().join("Code & Tools");
    let script = "abcdef1234/resources/app/out/cli.js";
    for name in ["Code.exe", "0123456789/resources/app/out/cli.js", script] {
        install_file(&install, name, b"");
    }
    install_file(
        &install,
        "bin/code.cmd",
        br#""%~dp0..\Code.exe" "%~dp0..\abcdef1234\resources\app\out\cli.js" %*"#,
    );
    let installations = [tmp.path().join("missing"), install.clone()];
    for (root, expected) in [
        (r"C:\my repo", r"C:\my repo"),
        (r"\\?\C:\my repo", r"C:\my repo"),
        (r"\\server\share\my repo", r"\\server\share\my repo"),
        (r"\\?\UNC\server\share\my repo", r"\\server\share\my repo"),
    ] {
        let [project, focus] = ReviewEditor::VsCode
            .open_commands(&installations, Path::new(root), Path::new("a & b.rs"), 7)
            .unwrap();
        assert_eq!(project.get_args().nth(1), Some(OsStr::new(expected)));
        assert_eq!(Path::new(focus.get_args().next().unwrap()), install.join(script));
        assert_eq!(focus.get_args().last(), Some(OsStr::new(&format!(r"{expected}\a & b.rs:7:1"))));
    }
}

#[cfg(windows)]
#[test]
fn windows_review_editor_rejects_gui_only_installs_and_drive_relative_files() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Zed.exe"), b"").unwrap();
    let install = [tmp.path().to_owned()];
    let editor = ReviewEditor::Zed;
    let error = editor.open_commands(&install, tmp.path(), Path::new("a.rs"), 1).unwrap_err();
    assert!(error.to_string().contains("CLI"));
    for file in [r"D:a.rs", r"\a.rs", r"D:\a.rs", r"\\server\share\a.rs"] {
        let error = editor.open_commands(&install, tmp.path(), Path::new(file), 1).unwrap_err();
        assert!(error.to_string().contains("repository-relative"));
    }
}

#[cfg(windows)]
#[test]
fn windows_never_resolves_a_relative_cli_from_the_working_directory() {
    let tmp = tempfile::tempdir_in(".").unwrap();
    for name in ["Zed.exe", "bin/zed.exe"] {
        install_file(tmp.path(), name, b"");
    }
    let relative = [tmp.path().file_name().unwrap().into()];
    let error = ReviewEditor::Zed
        .open_commands(&relative, tmp.path(), Path::new("file.rs"), 1)
        .unwrap_err();
    assert!(error.to_string().contains("CLI"));
}

#[test]
fn custom_apps_use_the_chosen_bundle_and_fall_back_to_its_id_if_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("仓库 Tools.app");
    std::fs::create_dir(&path).unwrap();
    let app = RepositoryApp { path: Some(path.clone()), ..custom_app() };
    let root = dir.path();
    assert_eq!(
        app.open_command(root).get_args().collect::<Vec<_>>(),
        [OsStr::new("-a"), path.as_os_str(), OsStr::new("--"), root.as_os_str(),]
    );
    std::fs::remove_dir(&path).unwrap();
    assert_eq!(
        app.open_command(root).get_args().collect::<Vec<_>>(),
        [OsStr::new("-b"), OsStr::new(&app.bundle_id), OsStr::new("--"), root.as_os_str(),]
    );
}

#[test]
fn manages_order_placement_and_removal_without_duplicates() {
    let mut apps = RepositoryApps::default();
    let custom = custom_app();
    let id = &custom.bundle_id;
    apps.add(custom.clone()).unwrap();
    assert!(apps.add(custom.clone()).is_err());
    assert_eq!(
        apps.actions(id).collect::<Vec<_>>(),
        [AppEdit::Earlier, AppEdit::Place(AppPlacement::Menu), AppEdit::Remove,]
    );
    assert!(!apps.edit(id, AppEdit::Later));
    assert!(apps.edit(id, AppEdit::Earlier));
    assert_eq!(apps.all()[2], custom);
    assert!(apps.edit(id, AppEdit::Place(AppPlacement::Menu)));
    assert!(apps.actions(id).any(|edit| edit == AppEdit::Place(AppPlacement::Toolbar)));
    let (toolbar, menu) = apps.for_toolbar(2, true);
    assert_eq!(names(&toolbar), ["VS Code", "Zed"]);
    assert_eq!(names(&menu), ["Tools", "Rex Terminal"]);
    let (toolbar, menu) = apps.for_toolbar(10, true);
    assert_eq!(names(&toolbar), ["VS Code", "Zed", "Rex Terminal"]);
    assert_eq!(names(&menu), ["Tools"]);
    assert!(apps.edit(id, AppEdit::Remove));
    assert!(apps.actions(id).next().is_none());
    assert!(apps.for_toolbar(10, true).1.is_empty());
    assert!(!apps.actions("com.microsoft.VSCode").any(|edit| edit == AppEdit::Earlier));
}

#[test]
fn ssh_toolbar_and_menu_only_offer_remote_editors() {
    let mut apps = RepositoryApps::default();
    apps.edit("dev.zed.Zed", AppEdit::Place(AppPlacement::Menu));
    apps.add(RepositoryApp {
        name: "Explorer".into(),
        placement: AppPlacement::Menu,
        ..custom_app()
    })
    .unwrap();

    let (toolbar, menu) = apps.for_toolbar(10, false);
    assert_eq!(names(&toolbar), ["VS Code"]);
    assert_eq!(names(&menu), ["Zed"]);
    let (toolbar, menu) = apps.for_toolbar(0, false);
    assert!(toolbar.is_empty());
    assert_eq!(names(&menu), ["VS Code", "Zed"]);
}

#[test]
fn dragging_an_app_moves_it_without_swapping_or_changing_placement() {
    let mut apps = RepositoryApps::default();
    let source = "com.microsoft.VSCode";
    let last = "com.superlogical.rex";
    assert!(apps.edit(source, AppEdit::Place(AppPlacement::Menu)));

    assert!(apps.reorder(source, last));
    assert_eq!(
        apps.all().iter().map(|app| app.name.as_str()).collect::<Vec<_>>(),
        ["Zed", "Rex Terminal", "VS Code"]
    );
    assert_eq!(apps.all()[2].placement, AppPlacement::Menu);
    assert!(apps.reorder(source, "dev.zed.Zed"));
    assert_eq!(apps.all()[0].bundle_id, source);

    let unchanged = apps.clone();
    assert!(!apps.reorder(source, source));
    assert!(!apps.reorder(source, "missing"));
    assert!(!apps.reorder("missing", last));
    assert_eq!(apps, unchanged);
}

#[test]
fn menu_moves_match_dragging_to_the_adjacent_row() {
    let mut menu = RepositoryApps::default();
    let mut drag = menu.clone();
    let source = "dev.zed.Zed";
    let target = "com.superlogical.rex";
    assert!(menu.edit(source, AppEdit::Later));
    assert!(drag.reorder(source, target));
    assert_eq!(menu, drag);

    assert!(menu.edit(source, AppEdit::Earlier));
    assert!(drag.reorder(source, target));
    assert_eq!(menu, drag);
    assert_eq!(menu, RepositoryApps::default());
}

fn custom_app() -> RepositoryApp {
    RepositoryApp {
        name: "Tools".into(),
        bundle_id: "test.tools".into(),
        path: None,
        placement: AppPlacement::Toolbar,
    }
}

fn names<'a>(apps: &[&'a RepositoryApp]) -> Vec<&'a str> {
    apps.iter().map(|app| app.name.as_str()).collect()
}

#[test]
fn bundled_icons_rasterize_in_color() {
    let renderer = SvgRenderer::new(Arc::new(()));
    let icons: [&[u8]; 3] = [
        include_bytes!("../assets/icons/vscode.svg"),
        include_bytes!("../assets/icons/zed.svg"),
        include_bytes!("../assets/icons/rex.svg"),
    ];
    for svg in icons {
        let image = renderer.render_single_frame(svg, 1.).unwrap();
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] == 255 && (p[0] != p[1] || p[1] != p[2]))
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn reads_app_metadata_and_icon_from_a_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Tools.app");
    let contents = bundle.join("Contents");
    std::fs::create_dir_all(&contents).unwrap();
    std::fs::write(
        contents.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>test.tools</string>
<key>CFBundleDisplayName</key><string>My Tools</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>"#,
    )
    .unwrap();
    let app = RepositoryApp::from_bundle(bundle.clone()).unwrap();
    assert_eq!(app.name, "My Tools");
    assert_eq!(app.bundle_id, "test.tools");
    assert_eq!(app.path, Some(bundle));
    assert!(app.icon_png().unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(RepositoryApp::from_bundle(dir.path().into()).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn reports_failure_without_opening_a_missing_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("missing repo");
    let status = std::process::Command::new("git").args(["init", "-q"]).arg(&root).status();
    assert!(status.unwrap().success());
    let repo = gitui_rs::git::Repository::open(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    for app in RepositoryApps::default().all() {
        let error = app.open(&repo).unwrap_err();
        assert!(error.to_string().contains(&app.name), "{error}");
    }
}
