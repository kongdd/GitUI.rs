#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(super) use macos::put;

#[cfg(not(target_os = "macos"))]
use {anyhow::Result, std::path::Path};

#[cfg(windows)]
pub(super) fn put(path: &Path) -> Result<()> {
    Ok(trash::delete(path)?)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn put(_: &Path) -> Result<()> {
    anyhow::bail!("Moving files to Trash requires macOS");
}
