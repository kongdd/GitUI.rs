#![cfg(unix)]

use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn opens_current_directory_unless_paths_are_given() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cwd = root.join("仓库 目录");
    fs::create_dir(&cwd).unwrap();

    let open = root.join("open");
    fs::write(&open, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();

    let launcher = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/gitui");
    for (args, paths) in [
        (&[][..], vec![cwd.clone()]),
        (
            &["other repo", "/another/repo"][..],
            vec![cwd.join("other repo"), "/another/repo".into()],
        ),
    ] {
        let output = Command::new("/bin/sh")
            .arg(launcher)
            .args(args)
            .current_dir(&cwd)
            .env("PWD", &cwd)
            .env("PATH", &root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        let stdout = std::str::from_utf8(&output.stdout).unwrap();
        let mut lines = stdout.lines();
        assert_eq!(
            lines.by_ref().take(3).collect::<Vec<_>>(),
            ["-a", "/Applications/GitUI.app", "--"]
        );
        assert!(lines.eq(paths.iter().map(|path| path.to_str().unwrap())), "{stdout}");
    }
}
