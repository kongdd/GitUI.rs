use std::{fs, os::unix::fs::symlink};

use super::put_in_recycle;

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
    symlink(nested_recycle, volume.path().join("#recycle")).unwrap();
    assert!(!put_in_recycle(&path, volume.path()).unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), "keep");
}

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
