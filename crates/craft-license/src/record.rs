use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use anyhow::{Context, Result};

#[cfg(target_os = "macos")]
pub(super) fn load_keychain(service: &str, initial: &[u8]) -> Result<Vec<u8>> {
    use security_framework::{os::macos::keychain::SecKeychain, passwords::get_generic_password};
    const ACCOUNT: &str = "trial";
    const ITEM_NOT_FOUND: i32 = -25300;
    const DUPLICATE_ITEM: i32 = -25299;

    match get_generic_password(service, ACCOUNT) {
        Err(error) if error.code() == ITEM_NOT_FOUND => {
            match SecKeychain::default()?.add_generic_password(service, ACCOUNT, initial) {
                Ok(()) => Ok(initial.to_vec()),
                Err(error) if error.code() == DUPLICATE_ITEM => {
                    Ok(get_generic_password(service, ACCOUNT)?)
                }
                Err(error) => Err(error.into()),
            }
        }
        result => Ok(result?),
    }
}

pub(super) fn load_file(path: &Path, initial: &[u8]) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(record) => return Ok(record),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let dir = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(initial)?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(initial.to_vec()),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => Ok(fs::read(path)?),
        Err(error) => Err(error.into()),
    }
}
