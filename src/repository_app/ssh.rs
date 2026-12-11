use std::path::Path;

use anyhow::{Context, Result, ensure};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::json;

use crate::git::ssh::Host;

const PATH_ESCAPE: &AsciiSet =
    &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'.').remove(b'_').remove(b'~');

use super::ReviewEditor;

#[cfg(test)]
#[path = "../../tests/repository_app/ssh_review.rs"]
mod tests;

impl ReviewEditor {
    pub(super) fn ssh_url(self, host: &Host, root: &Path) -> Result<String> {
        let path = encode_path(path_text(root)?).to_string();
        Ok(match self {
            Self::VsCode => {
                // A trailing slash disambiguates folders named *.code-workspace or ending in :line.
                let authority = vscode_authority(host);
                format!(
                    "vscode://vscode-remote/ssh-remote+{authority}{}/",
                    path.trim_end_matches('/')
                )
            }
            Self::Zed => format!("zed://ssh/{host}{path}"),
        })
    }

    pub(super) fn ssh_review_args(
        self,
        host: &Host,
        root: &Path,
        file: &Path,
        line: usize,
    ) -> Result<[Vec<String>; 2]> {
        ensure!(line > 0, "Editor lines start at 1");
        let prefix = match self {
            Self::VsCode => format!("vscode-remote://ssh-remote+{}", vscode_authority(host)),
            Self::Zed => format!("ssh://{host}"),
        };
        let project = format!("{prefix}{}", encode_path(path_text(root)?));
        let file = format!("{prefix}{}:{line}:1", encode_path(&file_path(root, file)?));
        Ok(match self {
            Self::VsCode => [
                vec![format!("--folder-uri={project}")],
                vec!["--reuse-window".into(), "--goto".into(), format!("--file-uri={file}")],
            ],
            Self::Zed => [vec![project], vec!["--existing".into(), file]],
        })
    }
}

pub(super) fn file_path(root: &Path, file: &Path) -> Result<String> {
    let file = path_text(file)?;
    // SSH paths are POSIX paths even when GitUI runs on Windows.
    ensure!(
        !file.split('/').any(|part| matches!(part, "" | "." | "..")),
        "Expected a repository-relative file path"
    );
    Ok(format!("{}/{file}", path_text(root)?.trim_end_matches('/')))
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str().context("Editor links require a UTF-8 remote path")
}

fn encode_path(path: &str) -> impl std::fmt::Display + '_ {
    utf8_percent_encode(path, PATH_ESCAPE)
}

fn vscode_authority(host: &Host) -> String {
    if host.user.is_none()
        && host.port.is_none()
        && !host.name.contains(':')
        && !host.name.bytes().any(|byte| byte.is_ascii_uppercase())
    {
        return host.name.clone();
    }
    // Remote - SSH encodes structured connection details as hex JSON.
    let mut options = json!({ "hostName": host.name });
    if let Some(user) = &host.user {
        options["user"] = json!(user);
    }
    if let Some(port) = host.port {
        options["port"] = json!(port);
    }
    options.to_string().bytes().map(|byte| format!("{byte:02x}")).collect()
}
