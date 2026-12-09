use {anyhow::Result, std::path::Path};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", windows))]
mod smb;

#[cfg(any(target_os = "macos", windows))]
pub(super) fn put(path: &Path) -> Result<()> {
    use anyhow::Context as _;

    let parent = path.parent().context("File has no parent")?.canonicalize()?;
    let name = path.file_name().context("File has no name")?;
    if smb::put(&parent, name)? {
        return Ok(());
    }
    let path = parent.join(name);
    #[cfg(target_os = "macos")]
    return macos::put(&path);
    #[cfg(windows)]
    Ok(trash::delete(&path)?)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn put(_: &Path) -> Result<()> {
    anyhow::bail!("Moving files to Trash requires macOS");
}
