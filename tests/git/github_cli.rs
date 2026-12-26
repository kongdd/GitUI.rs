use std::{env, fs, path::PathBuf, process::Command};

use super::gh_path;

#[test]
fn finds_gh_when_the_desktop_path_omits_it() {
    const TEST: &str = "git::github::tests::finds_gh_when_the_desktop_path_omits_it";
    const EXPECTED: &str = "GITUI_TEST_EXPECTED_GH";
    if let Some(expected) = env::var_os(EXPECTED) {
        let expected = PathBuf::from(expected);
        #[cfg(windows)]
        // Windows can reset ProgramFiles when starting the child, so set it here.
        // SAFETY: Windows supports setting environment variables from multiple threads.
        unsafe {
            env::set_var("ProgramFiles", expected.ancestors().nth(2).unwrap());
        }
        assert_eq!(gh_path().unwrap(), expected);
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("GitHub CLI");
    fs::create_dir(&tools).unwrap();
    let gh = tools.join(if cfg!(windows) { "gh.exe" } else { "gh" });
    fs::write(&gh, "").unwrap();
    let mut child = Command::new(env::current_exe().unwrap());
    child.args(["--exact", TEST]).env(EXPECTED, &gh).env("PATH", dir.path());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let shell = dir.path().join("login-shell");
        fs::write(
            &shell,
            "#!/bin/sh\n[ \"$1\" = -ilc ] || exit 1\nexport PATH=\"$GITUI_TEST_TOOLS:$PATH\"\nexec /bin/sh -c \"$2\"\n",
        )
        .unwrap();
        for file in [&shell, &gh] {
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        child.env("SHELL", shell).env("HOME", dir.path()).env("GITUI_TEST_TOOLS", &tools);
    }

    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
