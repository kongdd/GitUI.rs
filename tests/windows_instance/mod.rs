use std::os::windows::ffi::OsStringExt;

use super::*;
use crate::open_request::SshRequest;

#[test]
fn forwards_and_reconnects_without_admitting_a_second_server() -> io::Result<()> {
    let sid = user_sid()?;
    let name = format!(r"\\.\pipe\GitUI-test-{sid}-{}", std::process::id());
    let guard = create(&name, &sid)?;
    let error = create(&name, &sid).unwrap_err();
    assert!(matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
    ));

    let (incoming, requests) = async_channel::unbounded();
    listen(&guard, incoming)?;
    let mut abandoned = connect(&name, &sid)?;
    abandoned.write_all(&[0])?;
    drop(abandoned);

    let relative = OsString::from_wide(&[b'r' as u16, 0xd800]);
    let expected = std::env::current_dir()?.join(&relative);
    let ssh = "ssh://git@example.test/repo";
    forward(&mut connect(&name, &sid)?, [relative, ssh.into(), "mac:projects/app".into()])?;
    let request = requests.try_recv().unwrap();
    assert_eq!(request.paths, [expected]);
    assert_eq!(
        request.ssh,
        [ssh, "ssh://mac:~/projects/app"].map(|address| SshRequest::Direct(address.into()))
    );

    forward(&mut connect(&name, &sid)?, [])?;
    let request = requests.try_recv().unwrap();
    assert!(request.paths.is_empty());
    assert!(request.ssh.is_empty());

    drop(requests);
    assert!(forward(&mut connect(&name, &sid)?, []).is_err());
    Ok(())
}
