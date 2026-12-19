use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    fmt, fs,
    io::{Read, Seek, Write},
    net::Ipv6Addr,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    str::FromStr,
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::{os::unix::process::CommandExt as _, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, percent_encode};
use serde::{Deserialize, Serialize};
use wait_timeout::ChildExt;

use super::{
    GIT_OPTIONS, Repository, Status, finish, git_command, git_os_str, git_path,
    status::{branch_status_args, parse_branch_status},
    stdin_file,
};

#[cfg(unix)]
mod warm;
#[cfg(unix)]
pub use warm::WarmHost;

#[cfg(windows)]
mod windows;

// Non-interactive SSH shells often omit user tools and Homebrew from PATH.
const TOOL_PATH: &str =
    r#"export PATH="$PATH:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin"; "#;

const SSH_OPTIONS: &[&str] = &[
    "-T",
    "-oBatchMode=yes",
    "-oStrictHostKeyChecking=yes",
    "-oConnectTimeout=8",
    "-oServerAliveInterval=10",
    "-oServerAliveCountMax=2",
    "-oClearAllForwardings=yes",
    "-oForwardAgent=no",
];
const SSH_TIMEOUT: Duration = Duration::from_secs(30);
const CLONE_TIMEOUT: Duration = Duration::from_secs(600);
const PATH_ESCAPE: &AsciiSet = &CONTROLS.add(b' ').add(b'%').add(b'#').add(b'?');

pub enum LoadPhase {
    FirstPage,
    History,
}

impl LoadPhase {
    pub fn measure<T>(self, load: impl FnOnce() -> Result<T>) -> Result<T> {
        let enabled = std::env::var_os("GITUI_TRACE_SSH").as_deref() == Some(OsStr::new("1"));
        let started = enabled.then(Instant::now);
        let result = load();
        if let Some(started) = started {
            let phase = match self {
                Self::FirstPage => "first-page",
                Self::History => "history",
            };
            let status = if result.is_ok() { "ok" } else { "error" };
            let _ = writeln!(
                std::io::stderr(),
                "gitui:ssh {phase} {}ms {status}",
                started.elapsed().as_millis()
            );
        }
        result
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) user: Option<String>,
    pub(crate) name: String,
    pub(crate) port: Option<u16>,
}

impl Host {
    fn split(address: &str) -> Result<(Self, &str)> {
        let (user, address) = match address.find('@') {
            Some(at) if !address[..at].contains(['/', ':', ']']) => {
                let (user, rest) = address.split_at(at);
                ensure!(valid_name(user), "Invalid SSH user.");
                (Some(user.to_owned()), &rest[1..])
            }
            _ => (None, address),
        };
        let (name, rest) = if let Some(address) = address.strip_prefix('[') {
            let (name, rest) = address.split_once(']').context("Unclosed IPv6 address.")?;
            name.parse::<Ipv6Addr>().context("Invalid IPv6 address.")?;
            (name, rest)
        } else {
            let (name, rest) = address.split_at(address.find([':', '/']).unwrap_or(address.len()));
            ensure!(valid_name(name), "Invalid SSH host.");
            (name, rest)
        };
        Ok((Self { user, name: name.into(), port: None }, rest))
    }

    fn split_url(address: &str, browse: bool) -> Result<(Self, AddressPath<'_>)> {
        let (mut host, rest) = Self::split(address)?;
        ensure!(rest.is_empty() || rest.starts_with([':', '/']), "Invalid SSH address.");
        let path = match rest.strip_prefix(':') {
            Some(path)
                if browse && (path.starts_with('/') || path == "~" || path.starts_with("~/")) =>
            {
                return Ok((host, AddressPath::Literal(path)));
            }
            Some(port) => {
                let (port, path) = port.split_at(port.find('/').unwrap_or(port.len()));
                host.port =
                    Some(port.parse::<u16>().ok().filter(|&p| p > 0).context("Invalid SSH port.")?);
                path
            }
            None => rest,
        };
        Ok((host, AddressPath::Url(path)))
    }
}

enum AddressPath<'a> {
    Url(&'a str),
    Literal(&'a str),
}

impl AddressPath<'_> {
    fn decode(&self) -> Result<Vec<u8>> {
        let bytes = match self {
            Self::Url(path) => percent_decode_str(path).collect(),
            Self::Literal(path) => path.as_bytes().to_vec(),
        };
        ensure!(!bytes.contains(&0), "Invalid SSH path.");
        Ok(bytes)
    }

    fn for_browse(&self) -> Result<PathBuf> {
        let decoded = self.decode()?;
        let path = decoded.as_slice();
        if path.is_empty() {
            return Ok("~".into());
        }
        if matches!(self, Self::Url(_)) && path.starts_with(b"/~") {
            ensure!(
                path == b"/~" || path.starts_with(b"/~/"),
                "Use an absolute path to browse another user's home."
            );
            return remote_path(&path[1..]);
        }
        remote_path(path)
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        if self.name.contains(':') {
            write!(f, "[{}]", self.name)?;
        } else {
            f.write_str(&self.name)?;
        }
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Recognize CLI SSH addresses without interpreting local paths as hosts.
pub fn cli_address(arg: &OsStr) -> Option<Cow<'_, str>> {
    let address = arg.to_str()?;
    if address.starts_with("ssh://") {
        return Some(Cow::Borrowed(address));
    }
    if windows_drive(address) {
        return None;
    }
    let (host, rest) = Host::split(address).ok()?;
    let path = rest.strip_prefix(':')?;
    match path {
        "" => Some(format!("ssh://{host}:~").into()),
        _ if path.starts_with("//") => None,
        _ if path.starts_with('/') || path == "~" || path.starts_with("~/") => {
            Some(format!("ssh://{host}:{path}").into())
        }
        _ => Some(format!("ssh://{host}:~/{path}").into()),
    }
}

fn windows_drive(address: &str) -> bool {
    matches!(address.as_bytes(), [letter, b':', tail @ ..]
        if letter.is_ascii_alphabetic()
            && (cfg!(windows) || tail.starts_with(b"/") || tail.starts_with(b"\\")))
}

#[derive(Clone, Debug, Deserialize, Hash, PartialEq, Eq, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct SshLocation {
    pub(crate) host: Host,
    path: PathBuf,
}

impl FromStr for SshLocation {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let address = input
            .strip_prefix("ssh://")
            .context("Enter an ssh:// address, or choose Clone to Local…")?;
        let (host, path) = Host::split_url(address, true)?;
        Ok(Self { host, path: path.for_browse()? })
    }
}

impl TryFrom<String> for SshLocation {
    type Error = anyhow::Error;

    fn try_from(address: String) -> Result<Self> {
        let address = address.strip_prefix("ssh://").context("Invalid saved SSH address.")?;
        let (host, path) = Host::split_url(address, false)?;
        let path = path.decode()?;
        ensure!(path.starts_with(b"/"), "Expected an absolute saved SSH path.");
        Ok(Self { host, path: remote_path(&path)? })
    }
}

impl From<SshLocation> for String {
    fn from(location: SshLocation) -> Self {
        location.to_string()
    }
}

impl fmt::Display for SshLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_address(f, &self.host, &self.path)
    }
}

fn write_address(f: &mut impl fmt::Write, host: &Host, path: &Path) -> fmt::Result {
    let path = percent_encode(path.as_os_str().as_encoded_bytes(), PATH_ESCAPE);
    write!(f, "ssh://{host}{path}")
}

impl SshLocation {
    pub fn from_repository(repo: &Repository) -> Option<Self> {
        Some(Self { host: repo.ssh_host()?.clone(), path: repo.root().to_owned() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn hostname(&self) -> &str {
        &self.host.name
    }

    pub fn same_host(&self, other: &Self) -> bool {
        self.host == other.host
    }

    pub fn open_repository(&self) -> Result<(Repository, Status)> {
        let visit = Connection::new(self.host.clone())?.visit(&self.path)?;
        match visit {
            SshVisit::Repository(repo, status) if self.matches_repository(&repo) => {
                Ok((repo, status))
            }
            _ => bail!("No repository at {self}."),
        }
    }

    pub fn matches_repository(&self, repository: &Repository) -> bool {
        self.path.as_os_str().as_encoded_bytes().starts_with(b"/")
            && repository.ssh_host() == Some(&self.host)
            && repository.root() == self.path
    }

    pub fn visit(self) -> Result<SshVisit> {
        Connection::new(self.host)?.visit(&self.path)
    }
}

pub enum SshVisit {
    Directory(SshDirectory),
    Repository(Repository, Status),
}

pub struct SshDirectory {
    ssh: Connection,
    pub path: PathBuf,
    pub children: Vec<PathBuf>,
}

impl SshDirectory {
    pub fn label(&self) -> String {
        self.ssh.label(&self.path)
    }

    pub fn visit(&self, path: &Path) -> Result<SshVisit> {
        ensure!(
            path.as_os_str().as_encoded_bytes().starts_with(b"/"),
            "Expected an absolute remote path."
        );
        self.ssh.visit(path)
    }
}

#[derive(Clone)]
pub(super) struct Connection {
    pub(super) host: Host,
    pub(super) anonymous_reset: std::sync::Arc<std::sync::atomic::AtomicI64>,
    #[cfg(unix)]
    socket: Arc<tempfile::TempDir>,
    #[cfg(test)]
    client: PathBuf,
}

impl Connection {
    fn new(host: Host) -> Result<Self> {
        Ok(Self {
            #[cfg(unix)]
            socket: warm::socket_for(&host)?,
            host,
            anonymous_reset: Default::default(),
            #[cfg(test)]
            client: "ssh".into(),
        })
    }

    pub(super) fn same_host(&self, other: &Self) -> bool {
        self.host == other.host
    }

    pub(super) fn label(&self, path: &Path) -> String {
        let mut address = String::new();
        write_address(&mut address, &self.host, path).unwrap();
        address
    }

    fn command(&self, args: &[OsString], script: impl AsRef<OsStr>) -> Result<Command> {
        #[cfg(test)]
        let mut command = crate::process::command(&self.client);
        #[cfg(not(test))]
        let mut command = crate::process::command("ssh");
        // Do not let a broad SendEnv rule replace the remote GitHub identity.
        command.args(SSH_OPTIONS).env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN");
        #[cfg(unix)]
        command
            .args(["-oControlMaster=auto", "-oControlPersist=30s", "-S"])
            .arg(self.socket.path().join("s"));
        if let Some(user) = &self.host.user {
            command.args(["-l", user]);
        }
        if let Some(port) = self.host.port {
            command.args(["-p", &port.to_string()]);
        }
        // SSH takes one remote command string, not an argv. Quote every argument as bytes.
        let mut remote = OsString::from("sh -c ");
        quote(&mut remote, script.as_ref())?;
        remote.push(" gitui");
        for arg in args {
            remote.push(" ");
            quote(&mut remote, arg)?;
        }
        command.arg("--").arg(&self.host.name).arg(remote).stdin(Stdio::null());
        Ok(command)
    }

    fn visit(&self, path: &Path) -> Result<SshVisit> {
        let mut args = vec![path.as_os_str().to_owned()];
        args.extend(
            GIT_OPTIONS
                .into_iter()
                .chain(["-c", "core.fsmonitor=false"])
                .chain(branch_status_args())
                .map(OsString::from),
        );
        let bytes = LoadPhase::FirstPage
            .measure(|| finish(ssh_output(&mut self.command(&args, VISIT)?, SSH_TIMEOUT)?, false))
            .with_context(|| format!("Could not open {}:{}", self.host, path.display()))?;
        ensure!(bytes.ends_with(b"\0"), "Incomplete SSH response.");
        let mut fields = bytes.splitn(3, |&byte| byte == 0);
        let kind = fields.next();
        let root =
            fields.next().filter(|p| p.starts_with(b"/")).context("Invalid SSH response.")?;
        let path = remote_path(root)?;
        let payload = fields.next().context("Invalid SSH response.")?;
        match kind {
            Some(b"repo") => Ok(SshVisit::Repository(
                Repository { root: path, ssh: Some(self.clone()) },
                parse_branch_status(payload)?,
            )),
            Some(b"dir") => {
                let mut children = payload
                    .split(|&byte| byte == 0)
                    .filter(|name| !name.is_empty())
                    .map(|name| {
                        let parent = root.strip_suffix(b"/").unwrap_or(root);
                        remote_path(&[parent, b"/", name].concat())
                    })
                    .collect::<Result<Vec<_>>>()?;
                children.sort_unstable();
                Ok(SshVisit::Directory(SshDirectory { ssh: self.clone(), path, children }))
            }
            _ => bail!("Invalid SSH response."),
        }
    }

    pub(super) fn has_workflows(&self, root: &Path) -> Result<bool> {
        let script = r#"
for file in .github/workflows/* .github/workflows/.[!.]* .github/workflows/..?*; do
    case "$file" in
        *.yml|*.yaml)
            if [ -f "$file" ] && [ ! -L "$file" ]; then printf yes; exit; fi ;;
    esac
done
"#;
        Ok(!self.worktree_output(root, &[], script, None)?.is_empty())
    }

    pub(super) fn git_with(
        &self,
        directory: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        input: Option<fs::File>,
        env: &[(&str, &OsStr)],
    ) -> Result<Output> {
        let script = git_script(env, r#"exec git "$@""#)?;
        let mut command = self.git_command(directory, args, script)?;
        if let Some(input) = input {
            command.stdin(input);
        }
        ssh_output(&mut command, SSH_TIMEOUT)
    }

    pub(super) fn git_commit(&self, root: &Path, args: &[&str]) -> Result<Output> {
        let script = [TOOL_PATH, r#"exec git "$@""#].concat();
        ssh_output(&mut self.git_command(root, args, script)?, SSH_TIMEOUT)
    }

    pub(super) fn git_limited(
        &self,
        directory: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        limit: u64,
    ) -> Result<Vec<u8>> {
        // Cap stdout before SSH sends it. Keep Git's exit status separate from head's.
        let script = format!(
            r#"
status=$(mktemp) || exit
trap 'rm -f "$status"' EXIT
{{ git "$@" 2>/dev/null; printf '%s\n' "$?" >"$status"; }} | head -c {limit} || exit
read -r code <"$status" || exit
exit "$code"
"#
        );
        let output = ssh_output(&mut self.git_command(directory, args, script)?, SSH_TIMEOUT)?;
        if output.status.code() == Some(141) && output.stdout.len() as u64 == limit {
            return Ok(output.stdout); // Git received SIGPIPE after head read the requested prefix.
        }
        finish(output, false)
    }

    pub(super) fn rebase(
        &self,
        root: &Path,
        args: &[&str],
        todo: fs::File,
        env: &[(&str, &OsStr)],
    ) -> Result<Output> {
        let script = git_script(
            env,
            r#"
todo=$(mktemp) || exit
trap 'rm -f "$todo"' 0
cat >"$todo" || exit
GITUI_REBASE_TODO="$todo" git "$@" </dev/null
"#,
        )?;
        ssh_output(self.git_command(root, args, script)?.stdin(todo), SSH_TIMEOUT)
    }

    pub(super) fn gh_output<const N: usize>(&self, args: [&str; N]) -> Result<Output> {
        let script = r#"
unset GH_DEBUG
export GH_HOST=github.com GH_PROMPT_DISABLED=1
exec gh "$@"
"#;
        let mut command = self.command(&args.map(OsString::from), [TOOL_PATH, script].concat())?;
        ssh_output(&mut command, SSH_TIMEOUT)
    }

    pub(super) fn check_fallback(&self, slug: &str, oid: &str, page: usize) -> Result<String> {
        let script = include_str!("ssh/checks.sh").replace('\r', "");
        let reset = self.anonymous_reset.load(std::sync::atomic::Ordering::Relaxed);
        let args = [slug.into(), oid.into(), page.to_string().into(), reset.to_string().into()];
        let mut command = self.command(&args, [TOOL_PATH, &script].concat())?;
        let bytes = finish(ssh_output(&mut command, SSH_TIMEOUT)?, false)?;
        Ok(String::from_utf8(bytes)?.trim().to_owned())
    }

    pub(super) fn git_sync(
        &self,
        directory: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<Output> {
        // Append after configured helpers. Only the remote gh may supply missing credentials.
        let script = r#"
exec git -c 'credential.https://github.com.helper=!lookup() {
    [ "$1" = get ] || return 0
    command -v gh >/dev/null || { echo "gh not found in the SSH session" >&2; return 0; }
    GH_HOST=github.com GH_PROMPT_DISABLED=1 GH_DEBUG= gh auth git-credential get
}; lookup' "$@"
"#;
        let mut command = self.git_command(directory, args, [TOOL_PATH, script].concat())?;
        ssh_output(&mut command, CLONE_TIMEOUT)
    }

    pub(super) fn worktree_output(
        &self,
        root: &Path,
        args: &[&OsStr],
        script: &str,
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let mut command = self.worktree_command(root, args, script)?;
        if let Some(input) = input {
            command.stdin(stdin_file(input)?);
        }
        finish(ssh_output(&mut command, SSH_TIMEOUT)?, false)
    }

    pub(super) fn git_each_path(
        &self,
        directory: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        paths: &[&Path],
    ) -> Result<Output> {
        let mut input = tempfile::tempfile()?;
        for path in paths {
            input.write_all(path.as_os_str().as_encoded_bytes())?;
            input.write_all(b"\0")?;
        }
        input.rewind()?;
        // Diff --no-index exits 1 for a normal difference. Ignore unreadable files as well.
        let script = r#"exec xargs -0 -n 1 sh -c 'git "$@" 2>/dev/null || :' gitui "$@""#;
        ssh_output(self.git_command(directory, args, script)?.stdin(input), SSH_TIMEOUT)
    }

    fn git_command(
        &self,
        directory: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        script: impl AsRef<OsStr>,
    ) -> Result<Command> {
        let args = GIT_OPTIONS
            .into_iter()
            .chain(["-c", "core.fsmonitor=false"])
            .map(OsString::from)
            .chain(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        let mut command = OsString::from("export GIT_NO_LAZY_FETCH=1 GIT_TERMINAL_PROMPT=0; ");
        command.push(script);
        self.worktree_command(directory, args, command)
    }

    fn worktree_command(
        &self,
        root: &Path,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        script: impl AsRef<OsStr>,
    ) -> Result<Command> {
        let args = std::iter::once(root.as_os_str().to_owned())
            .chain(args.into_iter().map(|arg| arg.as_ref().to_owned()))
            .collect::<Vec<_>>();
        let mut command = OsString::from(r#"cd -P "$1" || exit; shift; "#);
        command.push(script);
        self.command(&args, command)
    }
}

fn git_script(env: &[(&str, &OsStr)], script: &str) -> Result<OsString> {
    let mut command = OsString::new();
    for (name, value) in env {
        command.push("export ");
        command.push(name);
        command.push("=");
        quote(&mut command, value)?;
        command.push("; ");
    }
    command.push(script);
    Ok(command)
}

fn ssh_output(command: &mut Command, timeout: Duration) -> Result<Output> {
    timed_output(command, timeout, "SSH operation")
}

pub(super) fn timed_output(
    command: &mut Command,
    timeout: Duration,
    operation: &str,
) -> Result<Output> {
    // Files allow the child to emit both streams without blocking on full pipes.
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    let job = windows::kill_on_close().context("Could not create SSH job")?;
    let mut child = command
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .with_context(|| format!("Could not start {operation}"))?;
    #[cfg(windows)]
    windows::attach(&job, &mut child).context("Could not attach SSH process to its job")?;
    let status = match child.wait_timeout(timeout) {
        Ok(Some(status)) => status,
        result => {
            #[cfg(unix)]
            // The unreaped child leads its own group, which can include SSH proxy helpers.
            unsafe {
                libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL)
            };
            #[cfg(windows)]
            drop(job);
            let _ = child.wait();
            result.with_context(|| format!("Could not wait for {operation}"))?;
            bail!("{operation} timed out after {timeout:?}.");
        }
    };
    let read = |file: &mut fs::File| -> Result<Vec<u8>> {
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    Ok(Output { status, stdout: read(&mut stdout)?, stderr: read(&mut stderr)? })
}

const VISIT: &str = r#"
unset CDPATH
case "$1" in
    /*) cd -P "$1" || exit ;;
    '~') cd -P "${HOME:?}" || exit ;;
    '~/'*) cd -P "${HOME:?}/${1#\~/}" || exit ;;
    *) exit 2 ;;
esac
shift
command -v git >/dev/null || { echo 'Git is not installed on this host.' >&2; exit 127; }
# Preserve newlines in the root by appending a sentinel before command substitution.
if root=$(git rev-parse --show-toplevel 2>/dev/null && printf .); then
    root=${root%??}
    cd -P "$root" || exit
    printf 'repo\000%s\000' "$root"
    export LC_ALL=C GIT_NO_LAZY_FETCH=1 GIT_TERMINAL_PROMPT=0
    exec git "$@"
fi
# Only a missing repository is a directory result. Preserve permission and Git errors.
if error=$(LC_ALL=C git rev-parse --show-toplevel 2>&1); then
    echo 'The repository changed during discovery. Try again.' >&2
    exit 1
fi
case "$error" in
    'fatal: not a git repository (or any '*) ;;
    *) printf '%s\n' "$error" >&2; exit 1 ;;
esac
[ -r . ] || { echo 'Cannot read the remote directory.' >&2; exit 1; }
printf 'dir\000%s\000' "$PWD"
for entry in ./* ./.[!.]* ./..?*; do
    if [ -d "$entry" ]; then printf '%s\000' "${entry#./}"; fi
done
"#;

fn remote_path(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(windows)]
    ensure!(
        !bytes.iter().any(|b| matches!(b, b'\\' | b':')),
        "This SSH path cannot be browsed on Windows."
    );
    git_path(bytes)
}

fn quote(output: &mut OsString, arg: &OsStr) -> Result<()> {
    output.push("'");
    let mut parts = arg.as_encoded_bytes().split(|&b| b == b'\'');
    output.push(git_os_str(parts.next().unwrap())?);
    for part in parts {
        output.push("'\\''");
        output.push(git_os_str(part)?);
    }
    output.push("'");
    Ok(())
}

pub struct SshClone {
    source: String,
    name: OsString,
}

impl FromStr for SshClone {
    type Err = anyhow::Error;

    fn from_str(source: &str) -> Result<Self> {
        let path = if let Some(address) = source.strip_prefix("ssh://") {
            Host::split_url(address, false)?.1
        } else {
            let (_, rest) = Host::split(source)?;
            AddressPath::Literal(
                rest.strip_prefix(':')
                    .filter(|path| !path.starts_with(':') && !path.starts_with("//"))
                    .context("Enter a Git SSH URL.")?,
            )
        };
        let path = path.decode()?;
        let name = path
            .rsplit(|&byte| byte == b'/')
            .find(|part| !matches!(*part, b"" | b"."))
            .context("The SSH URL needs a repository name.")?;
        let name = name.strip_suffix(b".git").unwrap_or(name);
        ensure!(!matches!(name, b"" | b"." | b".."), "The SSH URL needs a repository name.");
        let name = git_os_str(name)?;
        #[cfg(windows)]
        ensure!(
            name.to_str().is_some_and(windows::valid_folder_name),
            "The repository name is not a valid Windows folder name."
        );
        Ok(Self { source: source.into(), name: name.to_owned() })
    }
}

impl SshClone {
    pub fn into_parent(self, parent: &Path) -> Result<Repository> {
        self.clone_into(parent, &format!("ssh {}", SSH_OPTIONS.join(" ")), CLONE_TIMEOUT)
    }

    fn clone_into(self, parent: &Path, ssh_command: &str, timeout: Duration) -> Result<Repository> {
        let parent = parent.canonicalize()?;
        let destination = parent.join(&self.name);
        ensure!(!destination.try_exists()?, "{} already exists.", destination.display());
        let temporary = tempfile::Builder::new().prefix(".gitui-clone-").tempdir_in(&parent)?;
        let checkout = temporary.path().join("checkout");
        let output = ssh_output(
            git_command(&parent)
                .args(["clone", "--", &self.source])
                .arg(&checkout)
                .env("GIT_ALLOW_PROTOCOL", "ssh")
                .env("GIT_SSH_COMMAND", ssh_command)
                .env("GIT_SSH_VARIANT", "ssh")
                .stdin(Stdio::null()),
            timeout,
        )?;
        finish(output, false)?;
        publish_clone(&checkout, &destination)?;
        Repository::open(&destination)
    }
}

#[cfg(unix)]
fn publish_clone(checkout: &Path, destination: &Path) -> Result<()> {
    // Reserve the destination without replacing an existing directory or symlink.
    fs::create_dir(destination)
        .with_context(|| format!("Could not create {}", destination.display()))?;
    if let Err(error) = fs::rename(checkout, destination) {
        let _ = fs::remove_dir(destination);
        return Err(error)
            .with_context(|| format!("Could not move clone to {}", destination.display()));
    }
    Ok(())
}

#[cfg(windows)]
fn publish_clone(checkout: &Path, destination: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;

    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(checkout), wide(destination));
    // MoveFileW fails if the destination already exists, including directories.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("Could not move clone to {}", destination.display()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/git/ssh.rs"]
mod tests;
