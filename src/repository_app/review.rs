use std::{
    path::{Component, Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};

#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewEditor {
    VsCode,
    Zed,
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
        let [mut project, mut file] = installations
            .iter()
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| self.cli_commands(dir))
            .with_context(|| format!("Could not locate the {self:?} CLI"))?;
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
