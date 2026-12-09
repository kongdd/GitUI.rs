#![cfg(unix)]

use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn opens_current_directory_or_the_requested_paths_and_ssh_urls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cwd = root.join("仓库 目录");
    fs::create_dir(&cwd).unwrap();

    let open = root.join("open");
    fs::write(&open, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();

    let launcher = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/gitui");
    let ssh = "ssh://dev@[::1]:2222/仓库 raw\n%20%23%2525?#'+.git";
    let ssh_event = format!(
        "gitui://open-ssh?url={}",
        ssh.bytes().map(|byte| format!("%{byte:02x}")).collect::<String>()
    );
    let relative = "other repo #%.git";
    let relative_path = cwd.join(relative);
    let relative_path = relative_path.to_str().unwrap();
    for (app, args, targets) in [
        ("", &[][..], vec![cwd.to_str().unwrap()]),
        ("", &[relative, "/another/repo"][..], vec![relative_path, "/another/repo"]),
        (
            "/tmp/User Apps/GitUI.app",
            &[ssh, relative, "/another/repo"][..],
            vec![&ssh_event, relative_path, "/another/repo"],
        ),
    ] {
        let output = Command::new("/bin/sh")
            .arg(launcher)
            .args(args)
            .current_dir(&cwd)
            .env("PWD", &cwd)
            .env("GITUI_APP", app)
            .env(
                "PATH",
                env::join_paths([root.as_path(), "/usr/bin".as_ref(), "/bin".as_ref()]).unwrap(),
            )
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        let stdout = std::str::from_utf8(&output.stdout).unwrap();
        let mut lines = stdout.lines();
        let bundle = if app.is_empty() { "/Applications/GitUI.app" } else { app };
        assert_eq!(lines.by_ref().take(3).collect::<Vec<_>>(), ["-a", bundle, "--"]);
        assert!(lines.eq(targets), "{stdout}");
    }
}
