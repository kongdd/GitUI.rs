use std::{ffi::OsStr, fs};

#[cfg(target_os = "macos")]
use std::os::unix::fs::symlink;

use super::{put, put_in_recycle};

#[test]
fn local_volume_does_not_use_smb_recycle() {
    let volume = tempfile::tempdir().unwrap();
    let root = volume.path().canonicalize().unwrap();
    fs::create_dir(root.join("#recycle")).unwrap();
    let path = root.join("file");
    fs::write(&path, "keep").unwrap();
    assert!(super::platform::share(&root).unwrap().is_none());
    assert!(!put(&root, OsStr::new("file")).unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), "keep");
}

#[cfg(windows)]
#[test]
fn windows_smb_probe_failure_only_falls_back_on_local_drives() {
    use std::{io, path::Path};

    use super::platform::resolve_share;

    let local = tempfile::tempdir().unwrap();
    let local = local.path().canonicalize().unwrap();
    let failed_probe = || Err(io::Error::from(io::ErrorKind::PermissionDenied));
    assert!(resolve_share(&local, failed_probe()).unwrap().is_none());

    for share in [r"\\NAS\share", r"\\?\UNC\NAS\share"] {
        let error = resolve_share(Path::new(share), failed_probe()).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}

#[cfg(windows)]
#[test]
fn windows_smb_recycle_is_at_the_unc_share_root() {
    use std::path::Path;

    use super::platform::unc_root;

    for share in [r"\\NAS\share", r"\\?\UNC\NAS\share"] {
        let root = Path::new(share);
        let parent = root.join(r"mapped\folder");
        assert_eq!(unc_root(&parent).unwrap().join("#recycle"), root.join("#recycle"));
    }
    assert!(unc_root(Path::new(r"Z:\folder")).is_none());
}

#[test]
fn recycle_preserves_files_with_the_same_name() {
    let volume = tempfile::tempdir().unwrap();
    let recycle = volume.path().join("#recycle");
    fs::create_dir(&recycle).unwrap();
    let path = volume.path().join("Info.plist");
    for contents in ["first", "second"] {
        fs::write(&path, contents).unwrap();
        assert!(put_in_recycle(&path, volume.path()).unwrap());
        assert!(!path.exists());
    }
    let mut contents: Vec<_> = fs::read_dir(&recycle)
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path().join("Info.plist")).unwrap())
        .collect();
    contents.sort();
    assert_eq!(contents, ["first", "second"]);
}

#[test]
fn recycle_requires_a_real_directory_at_the_volume_root() {
    let volume = tempfile::tempdir().unwrap();
    let nested = volume.path().join("nested");
    let nested_recycle = nested.join("#recycle");
    fs::create_dir_all(&nested_recycle).unwrap();
    let path = nested.join("file");
    fs::write(&path, "keep").unwrap();
    assert!(!put_in_recycle(&path, volume.path()).unwrap());
    #[cfg(target_os = "macos")]
    {
        symlink(nested_recycle, volume.path().join("#recycle")).unwrap();
        assert!(!put_in_recycle(&path, volume.path()).unwrap());
    }
    assert_eq!(fs::read_to_string(path).unwrap(), "keep");
}

#[cfg(target_os = "macos")]
#[test]
fn recycle_moves_a_symlink_without_touching_its_target() {
    let volume = tempfile::tempdir().unwrap();
    let recycle = volume.path().join("#recycle");
    fs::create_dir(&recycle).unwrap();
    let target = volume.path().join("target");
    let link = volume.path().join("link");
    fs::write(&target, "keep").unwrap();
    symlink(&target, &link).unwrap();
    assert!(put_in_recycle(&link, volume.path()).unwrap());
    let moved = fs::read_dir(recycle).unwrap().next().unwrap().unwrap().path().join("link");
    assert_eq!(fs::read_link(&moved).unwrap(), target);
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    assert!(put_in_recycle(&moved, volume.path()).is_err());
}
