use std::{
    net::{TcpListener, TcpStream},
    process::Child,
    thread,
    time::{Duration, Instant},
};

use super::*;

struct Sshd(Child);

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Sshd {
    fn start(dir: &Path, config: &str, port: u16) -> Self {
        let config_path = dir.join("sshd_config");
        let log_path = dir.join("sshd.log");
        fs::write(&config_path, config).unwrap();
        let mut server = Self(
            Command::new("/usr/sbin/sshd")
                .args(["-D", "-e", "-f"])
                .arg(config_path)
                .stderr(fs::File::create(&log_path).unwrap())
                .spawn()
                .expect("start a local OpenSSH server"),
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while server.0.try_wait().unwrap().is_none() && Instant::now() < deadline {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return server;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("local sshd did not start: {}", fs::read_to_string(log_path).unwrap());
    }
}

fn verify_warm_transport(ssh: &Connection, client: &Path) {
    let mut second = Connection::new(ssh.host.clone()).unwrap();
    second.client = client.into();
    assert_eq!(ssh.socket.path(), second.socket.path());
    let socket = second.socket.path().join("s");
    let master = || {
        let output = Command::new(client)
            .args(["-S"])
            .arg(&socket)
            .args(["-O", "check", "--", &ssh.host.name])
            .output()
            .unwrap();
        output.status.success().then_some(output.stderr)
    };

    let warm = WarmHost::connect(ssh.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        if let Some(pid) = master() {
            break pid;
        }
        assert!(Instant::now() < deadline, "warm-up never established a master");
        thread::sleep(Duration::from_millis(25));
    };
    thread::sleep(Duration::from_secs(2)); // Beyond the test client's idle timeout.
    second.visit(Path::new("/")).unwrap();
    assert_eq!(master().as_ref(), Some(&pid));

    drop(warm);
    let deadline = Instant::now() + Duration::from_secs(5);
    while master().is_some() {
        assert!(Instant::now() < deadline, "idle master survived dropping its lease");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "requires a local OpenSSH server executable and loopback sockets"]
fn real_ssh_git_round_trip() {
    let temp = tempfile::Builder::new().prefix("gitui-ssh-test-").tempdir_in("/tmp").unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let home = dir.join("home");
    let target = dir.join("clones");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&target).unwrap();
    for key in ["host", "client"] {
        let output = Command::new("ssh-keygen")
            .args(["-qt", "ed25519", "-N", "", "-f"])
            .arg(dir.join(key))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
    let user = user.trim();
    let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let path = dir.display();
    let config = format!(
        "Port {port}\nListenAddress 127.0.0.1\nHostKey {path}/host\n\
         AuthorizedKeysFile {path}/client.pub\nPidFile {path}/sshd.pid\n\
         AllowUsers {user}\nAuthenticationMethods publickey\nUsePAM no\nStrictModes no\n\
         DisableForwarding yes\nSetEnv HOME={path}/home\n"
    );
    let host_key = fs::read_to_string(dir.join("host.pub")).unwrap();
    fs::write(dir.join("known_hosts"), format!("[127.0.0.1]:{port} {host_key}")).unwrap();
    let client = dir.join("ssh");
    fs::write(
        &client,
        "#!/bin/sh\nexec /usr/bin/ssh -F /dev/null -oGlobalKnownHostsFile=/dev/null \
         -oControlPersist=1s -oIdentitiesOnly=yes -i \"${0%/*}/client\" \
         -o \"UserKnownHostsFile=${0%/*}/known_hosts\" \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&client, fs::Permissions::from_mode(0o700)).unwrap();
    let _server = Sshd::start(&dir, &config, port);

    let location: SshLocation = format!("ssh://{user}@127.0.0.1:{port}/").parse().unwrap();
    let mut ssh = Connection::new(location.host).unwrap();
    ssh.client = client.clone();
    verify_warm_transport(&ssh, &client);
    let SshVisit::Directory(root) = ssh.visit(&location.path).unwrap() else {
        panic!("expected the remote root directory")
    };
    assert_eq!(root.path, Path::new("/"));
    let remote = check_worktree(&ssh, &home);
    let label = remote.ssh_label().unwrap();
    let address = label.parse::<SshLocation>().unwrap();
    let SshVisit::Repository(reopened, _) = ssh.visit(&address.path).unwrap() else {
        panic!("expected the encoded URL to open the worktree")
    };
    assert!(reopened.same_location(&remote));
    let source = label.parse::<SshClone>().unwrap();
    let cloned = source
        .clone_into(
            &target,
            &format!("{} {}", client.display(), SSH_OPTIONS.join(" ")),
            CLONE_TIMEOUT,
        )
        .unwrap();
    assert!(cloned.is_local());
    assert_eq!(cloned.root().file_name(), remote.root().file_name());
    assert!(!cloned.status().unwrap().has_changes());
    let commits = cloned.recent_commits().unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].id(), remote.recent_commits().unwrap()[0].id());

    write::configure_author(remote.root());
    write::trash_round_trip(&remote);
    write::sync_round_trip(&remote, &dir);
}
