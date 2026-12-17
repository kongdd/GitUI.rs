use std::{ffi::OsString, path::PathBuf};

use gitui_rs::{cli::Target, git::ssh::cli_address};
use percent_encoding::percent_decode_str;
use url::Url;

#[cfg(test)]
#[path = "../tests/workspace/open_request.rs"]
mod tests;

const SSH_EVENT: &str = "gitui://open-ssh?url=";
const SSH_SCHEME: &str = "ssh://";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SshRequest {
    Direct(String),
    Confirm(String),
}

#[derive(Default)]
pub(crate) struct OpenRequest {
    pub paths: Vec<PathBuf>,
    pub ssh: Vec<SshRequest>,
}

impl OpenRequest {
    pub(crate) fn from_targets(targets: impl IntoIterator<Item = Target>) -> Self {
        let mut request = Self::default();
        for target in targets {
            match target {
                Target::Path(path) => request.paths.push(path),
                Target::Ssh(address) => request.ssh.push(SshRequest::Direct(address)),
            }
        }
        request
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn from_args(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut request = Self::default();
        for arg in args {
            if let Some(address) = cli_address(&arg) {
                request.ssh.push(SshRequest::Direct(address.into_owned()));
            } else {
                request.paths.push(arg.into());
            }
        }
        request
    }

    pub(crate) fn from_urls(urls: Vec<String>) -> Self {
        let mut request = Self::default();
        for url in urls {
            #[cfg(target_os = "macos")]
            if let Some(address) = std::env::home_dir()
                .and_then(|home| gitui_rs::launcher_request::take(&home, &url))
                .filter(|address| address.starts_with(SSH_SCHEME))
            {
                request.ssh.push(SshRequest::Direct(address));
                continue;
            }
            if let Some(address) = url.strip_prefix(SSH_EVENT) {
                // Leave the inner URL's escapes for SshLocation to decode.
                if let Ok(address) = percent_decode_str(address).decode_utf8()
                    && address.starts_with(SSH_SCHEME)
                {
                    request.ssh.push(SshRequest::Confirm(address.into_owned()));
                }
            } else if let Ok(url) = Url::parse(&url)
                && url.scheme() == "file"
                && let Ok(path) = url.to_file_path()
            {
                request.paths.push(path);
            }
        }
        request
    }
}
