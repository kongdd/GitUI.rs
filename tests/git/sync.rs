use std::{fs, os::unix::fs::PermissionsExt};

use super::*;

#[test]
fn local_sync_only_asks_gh_for_missing_github_https_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let gh = root.join("mock gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
[ "$*" = "auth git-credential get" ] && [ "$GH_PROMPT_DISABLED" = 1 ] || exit 1
echo username=local
echo password=dummy
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let lookup = |url: &str, configured: bool| {
        let mut git = local_sync(root, Some(&gh));
        git.env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS");
        if configured {
            git.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "credential.helper")
                .env("GIT_CONFIG_VALUE_0", "!echo username=first; echo password=dummy");
        }
        let alias = format!("alias.lookup=!printf 'url={url}\\n\\n' | git credential fill");
        git.args(["-c", &alias, "lookup"]).output().unwrap()
    };
    let url = "https://github.com/org/repo.git";
    assert!(text(&lookup(url, false).stdout).contains("username=local"));
    assert!(text(&lookup(url, true).stdout).contains("username=first"));
    assert!(!lookup("http://github.com/org/repo.git", false).status.success());
    assert!(!lookup("https://github.com.example.org/org/repo.git", false).status.success());
}
