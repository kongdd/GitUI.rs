use std::{env, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use url::Url;

pub mod actions;

#[cfg(test)]
#[path = "../../tests/git/github_cli.rs"]
mod tests;

use super::{Repository, finish, git_command, ssh::Connection, text};

#[derive(Debug, PartialEq, Eq)]
pub enum GitHubTarget {
    Open(String),
    Publish,
    Unavailable,
}

#[derive(Clone, Copy)]
pub enum Visibility {
    Private,
    Public,
}

#[derive(Clone)]
enum Gh {
    Local(PathBuf),
    Remote(Connection),
}

#[derive(Clone)]
pub struct GitHub {
    gh: Gh,
    owner: String,
}

impl Repository {
    pub fn github_target(&self) -> Result<GitHubTarget> {
        self.github_target_from(&self.remotes()?)
    }

    fn github_target_from(&self, remotes: &[String]) -> Result<GitHubTarget> {
        if remotes.is_empty() {
            return Ok(GitHubTarget::Publish);
        }
        let names = remotes.iter().map(String::as_str);
        let ordered = names
            .clone()
            .filter(|&name| name == "origin")
            .chain(names.filter(|&name| name != "origin"));
        for name in ordered {
            if let Some(url) = self.github_remote(name, false)? {
                return Ok(GitHubTarget::Open(url));
            }
        }
        Ok(GitHubTarget::Unavailable)
    }

    fn github_remote(&self, name: &str, push: bool) -> Result<Option<String>> {
        let urls = text(
            &self.run(
                ["remote", "get-url", "--all"]
                    .into_iter()
                    .chain(push.then_some("--push"))
                    .chain(["--", name]),
            )?,
        );
        Ok(urls.lines().find_map(github_url))
    }
}

pub(super) fn gh_path() -> Result<PathBuf> {
    #[cfg(unix)]
    let dirs = env::split_paths(crate::process::tool_path());
    #[cfg(windows)]
    let path = env::var_os("PATH").unwrap_or_default();
    #[cfg(windows)]
    let dirs = env::split_paths(&path).chain(
        [("ProgramFiles", "GitHub CLI"), ("LOCALAPPDATA", r"Microsoft\WinGet\Links")]
            .into_iter()
            .filter_map(|(var, dir)| Some(PathBuf::from(env::var_os(var)?).join(dir))),
    );
    dirs.filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(if cfg!(windows) { "gh.exe" } else { "gh" }))
        .find(|path| {
            path.metadata().is_ok_and(|meta| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    if meta.permissions().mode() & 0o111 == 0 {
                        return false;
                    }
                }
                meta.is_file()
            })
        })
        .context("Install GitHub CLI (gh), then run `gh auth login` in Terminal.")
}

impl GitHub {
    pub fn discover(repo: &Repository) -> Result<Self> {
        Self::login(Gh::for_repo(repo)?)
    }

    pub fn authenticate(gh: PathBuf) -> Result<Self> {
        Self::login(Gh::Local(gh))
    }

    fn login(gh: Gh) -> Result<Self> {
        let owner = gh.output(["api", "user", "--jq", ".login"]).with_context(|| {
            format!("Check `gh auth status --hostname github.com` on {}.", gh.host())
        })?;
        ensure!(valid_name(&owner), "Invalid GitHub account name.");
        Ok(Self { gh, owner })
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn publish(&self, repo: &Repository, name: &str, visibility: Visibility) -> Result<String> {
        ensure!(self.gh.matches(repo), "GitHub account belongs to another host.");
        ensure!(valid_name(name), "Invalid GitHub repository name.");
        ensure!(
            repo.github_target()? == GitHubTarget::Publish,
            "A remote is already configured. No repository was created."
        );
        let branch = text(&repo.run(["branch", "--show-current"])?);
        let branch = branch.trim_end();
        let has_head = repo.has_head()?;
        ensure!(!branch.is_empty(), "Check out a branch before publishing.");

        let slug = format!("{}/{name}", self.owner);
        let visibility = match visibility {
            Visibility::Private => "--private",
            Visibility::Public => "--public",
        };
        self.gh
            .output(["repo", "create", &slug, visibility])
            .context("Could not create the GitHub repository")?;

        let url = format!("https://github.com/{slug}");
        repo.run(["remote", "add", "origin", &format!("{url}.git")])
            .with_context(|| format!("Created {url}, but could not add origin"))?;
        if has_head {
            self.push(repo, branch)
                .with_context(|| format!("Created {url}, but could not push {branch}"))?;
        }
        Ok(url)
    }

    fn push(&self, repo: &Repository, branch: &str) -> Result<()> {
        let branch = format!("refs/heads/{branch}");
        let refspec = format!("{branch}:{branch}");
        let args = [
            "push",
            "--no-mirror",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--set-upstream",
            "--",
            "origin",
            &refspec,
        ];
        let Gh::Local(gh) = &self.gh else {
            return repo.sync_command(args);
        };
        let output = git_command(repo.root())
            .env("GITUI_GH", gh)
            .env("GH_PROMPT_DISABLED", "1")
            .args([
                "-c",
                "credential.https://github.com.helper=",
                "-c",
                r#"credential.https://github.com.helper=!"$GITUI_GH" auth git-credential"#,
            ])
            .args(args)
            .output()
            .context("Could not run Git push")?;
        finish(output, false)?;
        Ok(())
    }
}

impl Gh {
    fn for_repo(repo: &Repository) -> Result<Self> {
        match &repo.ssh {
            Some(ssh) => Ok(Self::Remote(ssh.clone())),
            None => gh_path().map(Self::Local),
        }
    }

    fn host(&self) -> String {
        match self {
            Self::Local(_) => "this computer".into(),
            Self::Remote(ssh) => ssh.host.to_string(),
        }
    }

    fn matches(&self, repo: &Repository) -> bool {
        match (self, &repo.ssh) {
            (Self::Local(_), None) => true,
            (Self::Remote(ssh), Some(other)) => ssh.same_host(other),
            _ => false,
        }
    }

    fn output<const N: usize>(&self, args: [&str; N]) -> Result<String> {
        self.run(args, None)
    }

    fn run<const N: usize>(&self, args: [&str; N], timeout: Option<Duration>) -> Result<String> {
        let output = match self {
            Self::Remote(ssh) => ssh.gh_output(args)?,
            Self::Local(path) => {
                let mut command = crate::process::command(path);
                command
                    .args(args)
                    .env("GH_HOST", "github.com")
                    .env("GH_PROMPT_DISABLED", "1")
                    .env_remove("GH_DEBUG")
                    .stdin(Stdio::null());
                match timeout {
                    Some(limit) => super::ssh::timed_output(&mut command, limit, "GitHub CLI")?,
                    None => command.output().context("Could not run GitHub CLI")?,
                }
            }
        };
        if !output.status.success() {
            let detail = text(&output.stderr);
            bail!("GitHub CLI on {} exited with {}: {}", self.host(), output.status, detail.trim());
        }
        Ok(text(&output.stdout).trim().to_owned())
    }
}

pub fn valid_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && !matches!(name, "." | "..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn github_url(remote: &str) -> Option<String> {
    let url = if remote.contains("://") {
        Url::parse(remote).ok()?
    } else {
        let (host, path) = remote.split_once(':')?;
        Url::parse(&format!("ssh://{host}/{path}")).ok()?
    };
    match (url.scheme(), url.host_str()?) {
        ("http" | "https" | "ssh" | "git", host) if host.eq_ignore_ascii_case("github.com") => {}
        ("ssh", host) if host.eq_ignore_ascii_case("ssh.github.com") => {}
        _ => return None,
    }
    let (owner, name) = url.path().trim_matches('/').split_once('/')?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (valid_name(owner) && valid_name(name)).then(|| format!("https://github.com/{owner}/{name}"))
}
