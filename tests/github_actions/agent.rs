use super::{install, plist};

#[test]
fn replacing_the_executable_updates_the_launch_agent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent.plist");
    let original = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    let replacement = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    let socket = "/tmp/gitui-checks";
    let before = plist(socket, &original.as_file().metadata().unwrap());
    let after = plist(socket, &replacement.as_file().metadata().unwrap());

    assert!(install(&path, &before).unwrap());
    assert!(!install(&path, &before).unwrap());
    assert!(install(&path, &after).unwrap());
    assert!(!install(&path, &after).unwrap());
}
