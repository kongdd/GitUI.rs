use std::{
    fs::{self, DirBuilder, File},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};

use tempfile::{Builder, TempPath};

const EVENT: &str = "gitui://launch-ssh?request=";
const TOKEN_LEN: usize = 24;

fn directory(home: &Path) -> PathBuf {
    home.join("Library/Caches/GitUI/ssh-requests")
}

fn check_directory(path: &Path, home: &Path) -> io::Result<()> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != home.metadata()?.uid()
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "SSH request directory is not private",
        ));
    }
    Ok(())
}

pub fn create(home: &Path, address: &str) -> io::Result<(String, TempPath)> {
    let dir = directory(home);
    DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    check_directory(&dir, home)?;
    let mut request = Builder::new().prefix("").rand_bytes(TOKEN_LEN).tempfile_in(dir)?;
    request.write_all(address.as_bytes())?;
    let token = request.path().file_name().and_then(|name| name.to_str()).unwrap();
    Ok((format!("{EVENT}{token}"), request.into_temp_path()))
}

pub fn take(home: &Path, url: &str) -> Option<String> {
    let token = url.strip_prefix(EVENT)?;
    if token.len() != TOKEN_LEN || !token.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let dir = directory(home);
    check_directory(&dir, home).ok()?;
    let path = dir.join(token);
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut request = File::open(&path).ok()?;
    // Consume the local proof once; a URL alone must not authorize an SSH connection.
    fs::remove_file(path).ok()?;
    if metadata.modified().ok()?.elapsed().ok()? > Duration::from_secs(300) {
        return None;
    }
    let mut address = String::new();
    request.read_to_string(&mut address).ok()?;
    Some(address)
}
