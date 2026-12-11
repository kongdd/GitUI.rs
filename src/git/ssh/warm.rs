use std::{
    collections::HashMap,
    io::{PipeWriter, pipe},
    process::Stdio,
    sync::{Arc, LazyLock, Mutex, Weak},
    thread::{self, JoinHandle},
};

use anyhow::Result;
use tempfile::TempDir;

use super::{Connection, Host, SshLocation};

pub(super) fn socket_for(host: &Host) -> Result<Arc<TempDir>> {
    static SOCKETS: LazyLock<Mutex<HashMap<Host, Weak<TempDir>>>> = LazyLock::new(Default::default);
    let mut sockets = SOCKETS.lock().expect("SSH socket pool poisoned");
    if let Some(socket) = sockets.get(host).and_then(Weak::upgrade) {
        return Ok(socket);
    }
    sockets.retain(|_, socket| socket.strong_count() > 0);
    let socket = Arc::new(tempfile::Builder::new().prefix("gitui-").tempdir_in("/tmp")?);
    sockets.insert(host.clone(), Arc::downgrade(&socket));
    Ok(socket)
}

/// An idle channel pins the multiplexed transport without polling. Closing our
/// pipe (also on process exit) lets the remote shell finish without a cleanup RPC.
pub struct WarmHost {
    host: Host,
    _input: PipeWriter,
    worker: JoinHandle<()>,
}

impl WarmHost {
    pub fn start(location: &SshLocation) -> Result<Self> {
        Self::connect(Connection::new(location.host.clone())?)
    }

    pub(super) fn connect(connection: Connection) -> Result<Self> {
        let (reader, writer) = pipe()?;
        let host = connection.host.clone();
        let mut command = connection.command(&[], "IFS= read -r idle || :")?;
        command.stdin(reader).stdout(Stdio::null()).stderr(Stdio::null());
        let worker = thread::Builder::new().name("gitui-ssh-warm".into()).spawn(move || {
            let _ = command.status();
            drop(connection);
        })?;
        Ok(Self { host, _input: writer, worker })
    }

    pub fn maintains(&self, location: &SshLocation) -> bool {
        self.host == location.host && !self.worker.is_finished()
    }
}
