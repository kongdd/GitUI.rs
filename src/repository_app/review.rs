use std::{
    path::{Component, Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};

use crate::git::{Area, Change, Repository};

#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewEditor {
    VsCode,
    Zed,
}

#[derive(Clone)]
pub struct ReviewTarget {
    repo: Repository,
    file: PathBuf,
}

impl ReviewTarget {
    pub fn for_change(repo: &Repository, change: &Change) -> Option<Self> {
        // Only these diffs have new-side line numbers in the worktree.
        (matches!(change.area, Area::Working | Area::Untracked) && change.file.code != 'D')
            .then(|| Self { repo: repo.clone(), file: change.file.path.clone() })
    }

    pub fn is_available(&self) -> bool {
        cfg!(any(target_os = "macos", windows))
            && if self.repo.is_local() {
                self.repo.root().join(&self.file).is_file()
            } else {
                super::ssh::file_path(self.repo.root(), &self.file).is_ok()
            }
    }

    pub fn open(&self, editor: ReviewEditor, line: usize) -> Result<()> {
        let root = self.repo.root();
        let Some(host) = self.repo.ssh_host() else {
            return editor.open_file(root, &self.file, line);
        };
        let args = editor.ssh_review_args(host, root, &self.file, line)?;
        let commands = editor.commands(&editor.installations()?)?;
        editor.run(commands.into_iter().zip(args).map(|(mut command, args)| {
            command.args(args);
            command
        }))
    }
}

impl ReviewEditor {
    /// Activate the project first, then navigate in its window (one-based line).
    pub fn open_commands(
        self,
        installations: &[PathBuf],
        root: &Path,
        relative_file: &Path,
        line: usize,
    ) -> Result<[Command; 2]> {
        ensure!(line > 0, "Editor lines start at 1");
        ensure!(
            relative_file.file_name().is_some()
                && relative_file
                    .components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
            "Expected a repository-relative file path"
        );
        let root = std::path::absolute(root)?;
        #[cfg(windows)]
        let root = windows::editor_path(root);
        let [mut project, mut file] = self.commands(installations)?;
        project.arg(&root);
        let mut location = root.join(relative_file).into_os_string();
        location.push(format!(":{line}:1"));
        match self {
            Self::VsCode => file.args(["--reuse-window", "--goto"]),
            Self::Zed => file.arg("--existing"),
        }
        .arg(location);
        Ok([project, file])
    }

    fn commands(self, installations: &[PathBuf]) -> Result<[Command; 2]> {
        installations
            .iter()
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| self.cli_commands(dir))
            .with_context(|| format!("Could not locate the {self:?} CLI"))
    }

    #[cfg(not(windows))]
    fn cli_commands(self, bundle: &Path) -> Option<[Command; 2]> {
        let cli = bundle.join(match self {
            Self::VsCode => "Contents/Resources/app/bin/code",
            Self::Zed => "Contents/MacOS/cli",
        });
        Some([(); 2].map(|_| crate::process::command(&cli)))
    }

    #[cfg(target_os = "macos")]
    fn installations(self) -> Result<Vec<PathBuf>> {
        use super::{VSCODE_BUNDLE_ID, ZED_BUNDLE_ID, macos};
        let id = match self {
            Self::VsCode => VSCODE_BUNDLE_ID,
            Self::Zed => ZED_BUNDLE_ID,
        };
        Ok(vec![macos::bundle_path(id).with_context(|| format!("Could not locate {id}"))?])
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn installations(self) -> Result<Vec<PathBuf>> {
        anyhow::bail!("Opening files in a review editor requires macOS or Windows")
    }

    pub fn open_file(self, root: &Path, relative_file: &Path, line: usize) -> Result<()> {
        let commands = self.open_commands(&self.installations()?, root, relative_file, line)?;
        ensure!(root.join(relative_file).is_file(), "File not found: {}", relative_file.display());
        self.run(commands)
    }

    fn run(self, commands: impl IntoIterator<Item = Command>) -> Result<()> {
        for mut command in commands {
            let output = command.output().with_context(|| format!("Could not launch {self:?}"))?;
            ensure!(
                output.status.success(),
                "{self:?} exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }
}
