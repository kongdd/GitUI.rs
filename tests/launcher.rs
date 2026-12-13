#![cfg(target_os = "macos")]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
};

use gitui_rs::launcher_request;

#[test]
fn herdr_rejects_missing_or_ambiguous_targets_before_opening_an_app() {
    for (args, message) in [
        (&[][..], "Usage:"),
        (&["/one", "/two"][..], "Usage:"),
        (&["ssh://dev@host:0/work"][..], "Invalid SSH port"),
        (&["ssh://dev@host/~/repo"][..], "absolute project path"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_gitui-launcher"))
            .arg("--focus-herdr")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(message), "{output:?}");
    }
}

#[test]
fn opens_current_directory_or_the_requested_paths_and_ssh_urls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cwd = root.join("仓库 目录");
    fs::create_dir(&cwd).unwrap();

    let open = root.join("open");
    fs::write(&open, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();

    let bundle = root.join("GitUI.app");
    let launcher = bundle.join("Contents/MacOS/gitui-launcher");
    let resource_launcher = bundle.join("Contents/Resources/gitui");
    let legacy_launcher = bundle.join("Contents/MacOS/gitui");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::create_dir_all(resource_launcher.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_gitui-launcher"), launcher).unwrap();
    symlink("../MacOS/gitui-launcher", &resource_launcher).unwrap();
    symlink("gitui-launcher", &legacy_launcher).unwrap();

    let ssh = "ssh://dev@[::1]:2222/仓库 raw\n%20%23%2525?#'+.git";
    let relative = "other repo #%.git";
    let relative_path = cwd.join(relative);
    let relative_path = relative_path.to_str().unwrap();
    for (entry, app, args, targets) in [
        (&resource_launcher, "", &[][..], vec![cwd.to_str().unwrap()]),
        (
            &legacy_launcher,
            "",
            &[relative, "/another/repo"][..],
            vec![relative_path, "/another/repo"],
        ),
        (
            &legacy_launcher,
            "/tmp/User Apps/GitUI.app",
            &[ssh, "mac:/srv/repo", "mac:projects/app", relative, "/another/repo"][..],
            vec![
                ssh,
                "ssh://mac:/srv/repo",
                "ssh://mac:~/projects/app",
                relative_path,
                "/another/repo",
            ],
        ),
    ] {
        let output = Command::new(entry)
            .args(args)
            .current_dir(&cwd)
            .env("GITUI_APP", app)
            .env("HOME", &root)
            .env("PATH", &root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        let stdout = std::str::from_utf8(&output.stdout).unwrap();
        let mut lines = stdout.lines();
        let app = if app.is_empty() { bundle.to_str().unwrap() } else { app };
        assert_eq!(lines.by_ref().take(3).collect::<Vec<_>>(), ["-a", app, "--"]);
        let targets_from_open = lines.map(|target| {
            if target.starts_with("gitui://") {
                assert!(!target.contains("ssh://"));
                let address =
                    launcher_request::take(&root, target).expect("valid launcher request");
                assert!(launcher_request::take(&root, target).is_none(), "replayed request");
                address
            } else {
                target.into()
            }
        });
        assert!(targets_from_open.eq(targets), "{stdout}");
    }
}
