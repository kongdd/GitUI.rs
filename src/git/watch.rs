use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use async_channel::Receiver;
use notify::event::{MetadataKind, ModifyKind};
use notify::{
    Config, Event, EventKind, EventKindMask, PathOp, PollWatcher, RecommendedWatcher, Watcher,
};

use super::{Area, Change, Repository, git_output_path};

#[derive(Debug, PartialEq, Eq)]
pub enum RefreshScope {
    Paths(HashSet<PathBuf>),
    Working,
    Repository,
}

impl RefreshScope {
    fn merge(&mut self, other: Self) {
        match (&mut *self, other) {
            (Self::Repository, _) | (Self::Working, Self::Paths(_)) => {}
            (Self::Paths(paths), Self::Paths(other)) => paths.extend(other),
            (_, scope) => *self = scope,
        }
    }

    pub fn affects(&self, change: &Change) -> bool {
        match self {
            Self::Paths(paths) => {
                change.area != Area::Staged
                    && change.file.paths().any(|file| {
                        paths.contains(file)
                            || paths.iter().any(|path| {
                                path_starts_with(file, path) || path_starts_with(path, file)
                            })
                    })
            }
            Self::Working | Self::Repository => true,
        }
    }
}

fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    if path.starts_with(prefix) {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;

        use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};

        let mut path = path.components();
        prefix.components().all(|prefix| {
            let Some(component) = path.next() else { return false };
            if component == prefix {
                return true;
            }
            let wide =
                |part: std::path::Component<'_>| part.as_os_str().encode_wide().collect::<Vec<_>>();
            let (a, b) = (wide(component), wide(prefix));
            // Compare explicit UTF-16 slices without relying on Unicode conversion or locale.
            unsafe {
                CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
                    == CSTR_EQUAL
            }
        })
    }
    #[cfg(not(windows))]
    false
}

pub struct Watch {
    _watcher: Box<dyn Watcher + Send>,
    wake: Receiver<()>,
    pending: Arc<Mutex<Option<RefreshScope>>>,
}

impl Watch {
    pub fn native(repo: &Repository) -> Result<Option<Self>> {
        if !is_local(repo.local_root()?) {
            return Ok(None);
        }
        let paths = Paths::resolve(repo)?;
        if [&paths.git, &paths.common].into_iter().all(|path| is_local(path)) {
            Self::start::<RecommendedWatcher>(&paths, config()).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn poll(repo: &Repository, interval: Duration) -> Result<Self> {
        Self::start::<PollWatcher>(&Paths::resolve(repo)?, config().with_poll_interval(interval))
    }

    fn start<W: Watcher + Send + 'static>(paths: &Paths, config: Config) -> Result<Self> {
        let (signal, wake) = async_channel::bounded(1);
        let pending = Arc::new(Mutex::new(None::<RefreshScope>));
        let watch_roots = paths.watch_roots();
        let paths = paths.clone();
        let scopes = pending.clone();
        let mut watcher = W::new(
            move |event: notify::Result<Event>| {
                let scope =
                    event.map_or(Some(RefreshScope::Repository), |event| paths.scope(event));
                if let Some(scope) = scope {
                    let mut pending = scopes.lock().unwrap();
                    match pending.as_mut() {
                        Some(current) => current.merge(scope),
                        None => *pending = Some(scope),
                    }
                    let _ = signal.try_send(());
                }
            },
            config,
        )?;
        watcher.update_paths(watch_roots)?;
        Ok(Self { _watcher: Box::new(watcher), wake, pending })
    }

    pub async fn ready(&self) -> bool {
        self.wake.recv().await.is_ok()
    }

    pub fn take_pending(&self) -> Option<RefreshScope> {
        self.pending.lock().unwrap().take()
    }
}

fn config() -> Config {
    Config::default()
        .with_event_kinds(EventKindMask::CORE)
        .with_follow_symlinks(false)
        .with_fsevent_latency(Duration::from_millis(50))
}

#[derive(Clone)]
struct Paths {
    root: PathBuf,
    git: PathBuf,
    common: PathBuf,
}

impl Paths {
    fn resolve(repo: &Repository) -> Result<Self> {
        let resolve = |arg| -> Result<PathBuf> {
            let bytes = repo.run(["rev-parse", "--path-format=absolute", arg])?;
            Ok(git_output_path(&bytes)?.canonicalize()?)
        };
        Ok(Self {
            root: repo.local_root()?.canonicalize()?,
            git: resolve("--git-dir")?,
            common: repo.common_git_dir()?,
        })
    }

    fn all(&self) -> [&Path; 3] {
        [&self.root, &self.git, &self.common]
    }

    fn watch_roots(&self) -> Vec<PathOp> {
        let mut roots = self.all();
        roots.sort_unstable();
        roots
            .iter()
            .enumerate()
            .filter(|&(i, path)| !roots[..i].iter().any(|parent| path.starts_with(parent)))
            .map(|(_, path)| PathOp::watch_recursive(path))
            .collect()
    }

    fn scope(&self, event: Event) -> Option<RefreshScope> {
        if event.need_rescan() || event.paths.is_empty() {
            return Some(RefreshScope::Repository);
        }
        let write_time =
            event.kind == EventKind::Modify(ModifyKind::Metadata(MetadataKind::WriteTime));
        event.paths.iter().filter_map(|path| self.path_scope(path, write_time)).reduce(
            |mut scope, next| {
                scope.merge(next);
                scope
            },
        )
    }

    fn path_scope(&self, path: &Path, write_time: bool) -> Option<RefreshScope> {
        // Polling reports directory mtime changes alongside the child events.
        if write_time && path.is_dir() {
            return None;
        }
        for dir in [&self.git, &self.common] {
            if let Ok(relative) = path.strip_prefix(dir) {
                return git_scope(relative);
            }
        }
        let path = path.strip_prefix(&self.root).ok()?;
        Some(if path == Path::new(".git") {
            RefreshScope::Repository
        } else if path.file_name().is_some_and(|name| name == ".gitattributes") {
            RefreshScope::Working
        } else {
            RefreshScope::Paths(HashSet::from([path.to_owned()]))
        })
    }
}

fn git_scope(path: &Path) -> Option<RefreshScope> {
    let name = path.file_name()?.as_encoded_bytes();
    if name.ends_with(b".lock") {
        return None;
    }
    if let Ok(relative) = path.strip_prefix("worktrees") {
        let mut parts = relative.components();
        parts.next(); // Linked worktree ID.
        let path = parts.as_path();
        if path.as_os_str().is_empty() {
            return Some(RefreshScope::Repository);
        }
        return admin_scope(path).filter(|scope| *scope == RefreshScope::Repository);
    }
    admin_scope(path)
}

fn admin_scope(path: &Path) -> Option<RefreshScope> {
    if ["refs", "reftable", "rebase-merge", "rebase-apply"]
        .iter()
        .any(|directory| path.starts_with(directory))
    {
        return Some(RefreshScope::Repository);
    }
    if ["index", "info/exclude", "info/attributes"].iter().any(|name| path == Path::new(name)) {
        return Some(RefreshScope::Working);
    }
    matches!(
        path.as_os_str().as_encoded_bytes(),
        b"HEAD"
            | b"locked"
            | b"gitdir"
            | b"packed-refs"
            | b"config"
            | b"config.worktree"
            | b"shallow"
            | b"MERGE_HEAD"
            | b"REVERT_HEAD"
            | b"CHERRY_PICK_HEAD"
            | b"sequencer"
            | b"BISECT_START"
    )
    .then_some(RefreshScope::Repository)
}

#[cfg(target_os = "macos")]
fn is_local(path: &Path) -> bool {
    use std::{ffi::CString, mem::MaybeUninit};

    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    let mut fs = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: statfs writes to fs on success; path is a live NUL-terminated string.
    unsafe {
        libc::statfs(path.as_ptr(), fs.as_mut_ptr()) == 0
            && fs.assume_init().f_flags & libc::MNT_LOCAL as u32 != 0
    }
}

#[cfg(not(target_os = "macos"))]
fn is_local(_path: &Path) -> bool {
    true
}
