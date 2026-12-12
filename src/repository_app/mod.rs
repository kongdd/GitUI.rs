use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::git::Repository;

#[cfg(target_os = "macos")]
pub mod herdr;
#[cfg(target_os = "macos")]
pub mod macos;
mod review;
mod ssh;

pub use review::{ReviewEditor, ReviewTarget};

pub fn install_herdr_plugin() -> Result<String> {
    let installer = std::env::current_exe()?
        .with_file_name(format!("herdr-gitui{}", std::env::consts::EXE_SUFFIX));
    let output =
        crate::process::command(&installer).arg("--install").output().with_context(|| {
            format!("Cannot run {}. Install the full GitUI package.", installer.display())
        })?;
    ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub const VSCODE_BUNDLE_ID: &str = "com.microsoft.VSCode";
pub const ZED_BUNDLE_ID: &str = "dev.zed.Zed";
pub const REX_BUNDLE_ID: &str = "com.superlogical.rex";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppPlacement {
    #[default]
    Toolbar,
    Menu,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RepositoryApp {
    pub name: String,
    pub bundle_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub placement: AppPlacement,
}

impl RepositoryApp {
    pub fn open_command(&self, root: &Path) -> Command {
        let mut command = self.launch_command();
        command.arg("--").arg(root);
        command
    }

    pub(crate) fn repository_command(&self, repo: &Repository) -> Result<Command> {
        let Some(host) = repo.ssh_host() else { return Ok(self.open_command(repo.root())) };
        let editor = self
            .ssh_editor()
            .with_context(|| format!("{} does not support SSH worktrees", self.name))?;
        let url = editor.ssh_url(host, repo.root())?;
        let mut command = self.launch_command();
        command.args(["-u", &url]);
        Ok(command)
    }

    fn launch_command(&self) -> Command {
        let mut command = Command::new("/usr/bin/open");
        if let Some(path) = self.preferred_path() {
            command.arg("-a").arg(path);
        } else {
            command.args(["-b", &self.bundle_id]);
        }
        command
    }

    fn ssh_editor(&self) -> Option<ReviewEditor> {
        match self.bundle_id.as_str() {
            VSCODE_BUNDLE_ID => Some(ReviewEditor::VsCode),
            ZED_BUNDLE_ID => Some(ReviewEditor::Zed),
            _ => None,
        }
    }

    pub fn open(&self, repo: &Repository) -> Result<()> {
        let output = self
            .repository_command(repo)?
            .output()
            .with_context(|| format!("Could not launch {}", self.name))?;
        ensure!(
            output.status.success(),
            "Could not open the repository in {}: {}",
            self.name,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    }

    fn preferred_path(&self) -> Option<&Path> {
        self.path.as_deref().filter(|path| path.is_dir())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct RepositoryApps(Vec<RepositoryApp>);

impl Default for RepositoryApps {
    fn default() -> Self {
        Self(
            [
                ("VS Code", VSCODE_BUNDLE_ID),
                ("Zed", ZED_BUNDLE_ID),
                ("Rex Terminal", REX_BUNDLE_ID),
            ]
            .map(|(name, bundle_id)| RepositoryApp {
                name: name.into(),
                bundle_id: bundle_id.into(),
                path: None,
                placement: AppPlacement::Toolbar,
            })
            .into(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppEdit {
    Earlier,
    Later,
    Place(AppPlacement),
    Remove,
}

impl RepositoryApps {
    pub fn all(&self) -> &[RepositoryApp] {
        &self.0
    }

    pub fn add(&mut self, app: RepositoryApp) -> Result<()> {
        ensure!(self.index(&app.bundle_id).is_none(), "{} is already added", app.name);
        self.0.push(app);
        Ok(())
    }

    pub fn actions(&self, bundle_id: &str) -> impl Iterator<Item = AppEdit> {
        self.index(bundle_id).into_iter().flat_map(|index| {
            let placement = match self.0[index].placement {
                AppPlacement::Menu => AppPlacement::Toolbar,
                AppPlacement::Toolbar => AppPlacement::Menu,
            };
            [
                (index > 0).then_some(AppEdit::Earlier),
                (index + 1 < self.0.len()).then_some(AppEdit::Later),
                Some(AppEdit::Place(placement)),
                Some(AppEdit::Remove),
            ]
            .into_iter()
            .flatten()
        })
    }

    pub fn edit(&mut self, bundle_id: &str, edit: AppEdit) -> bool {
        let Some(index) = self.index(bundle_id) else {
            return false;
        };
        match edit {
            AppEdit::Earlier if index > 0 => return self.move_app(index, index - 1),
            AppEdit::Later if index + 1 < self.0.len() => return self.move_app(index, index + 1),
            AppEdit::Place(placement) if self.0[index].placement != placement => {
                self.0[index].placement = placement
            }
            AppEdit::Remove => {
                self.0.remove(index);
            }
            _ => return false,
        }
        true
    }

    /// Move the app to the target row's position, preserving the order of the other apps.
    pub fn reorder(&mut self, source: &str, target: &str) -> bool {
        let (Some(from), Some(to)) = (self.index(source), self.index(target)) else {
            return false;
        };
        self.move_app(from, to)
    }

    pub fn for_toolbar(
        &self,
        limit: usize,
        is_local: bool,
    ) -> (Vec<&RepositoryApp>, Vec<&RepositoryApp>) {
        let (mut toolbar, mut menu) = (Vec::new(), Vec::new());
        for app in self.0.iter().filter(|app| is_local || app.ssh_editor().is_some()) {
            if app.placement == AppPlacement::Toolbar && toolbar.len() < limit {
                toolbar.push(app);
            } else {
                menu.push(app);
            }
        }
        (toolbar, menu)
    }

    fn move_app(&mut self, from: usize, to: usize) -> bool {
        if from == to {
            return false;
        }
        let app = self.0.remove(from);
        self.0.insert(to, app);
        true
    }

    fn index(&self, bundle_id: &str) -> Option<usize> {
        self.0.iter().position(|app| app.bundle_id == bundle_id)
    }
}
