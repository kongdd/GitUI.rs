use std::path::Path;

use anyhow::{Context, Result};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::json;

use crate::git::ssh::Host;

const PATH_ESCAPE: &AsciiSet =
    &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'.').remove(b'_').remove(b'~');

pub(super) enum SshEditor {
    VsCode,
    Zed,
}

impl SshEditor {
    pub(super) fn url(self, host: &Host, root: &Path) -> Result<String> {
        let root = root.to_str().context("Editor links require a UTF-8 remote path")?;
        let path = utf8_percent_encode(root, PATH_ESCAPE).to_string();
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
