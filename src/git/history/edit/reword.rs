use std::{collections::HashMap, ffi::OsStr, os::unix::ffi::OsStrExt};

use anyhow::{Context, Result, bail, ensure};

use super::payload;
use crate::git::{Repository, command, finish, git_command, text};

impl Repository {
    // Reuse every tree verbatim. Updating the branch to the new tip needs no index or checkout.
    pub(super) fn reword_ancestry(
        &self,
        head: &str,
        target: &str,
        message: &str,
    ) -> Result<String> {
        ensure!(!message.trim().is_empty(), "Enter a commit message.");
        let descendants = text(&self.run([
            "rev-list",
            "--reverse",
            "--topo-order",
            "--ancestry-path",
            &format!("{target}..{head}"),
            "--",
        ])?);
        ensure!(
            descendants.lines().last() == Some(head),
            "The commit is not on the current branch."
        );

        let sign = self.sign_rewritten_commits()?;
        let mut rewritten = HashMap::new();
        for id in std::iter::once(target).chain(descendants.lines()) {
            let message = (id == target).then_some(message.as_bytes());
            let commit = self.reword_commit(id, &rewritten, message, sign)?;
            rewritten.insert(id, commit);
        }
        rewritten.remove(head).context("No commits to rewrite.")
    }

    fn reword_commit(
        &self,
        id: &str,
        rewritten: &HashMap<&str, String>,
        message: Option<&[u8]>,
        sign: bool,
    ) -> Result<String> {
        let metadata = self.run([
            "show",
            "-s",
            "--no-notes",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--format=%T%x00%P%x00%an%x00%ae%x00%aI%x00%B%x00",
            id,
            "--",
        ])?;
        let mut fields = metadata.split(|&byte| byte == 0);
        let [Some(tree), Some(parents), Some(author), Some(email), Some(date), Some(original)] =
            std::array::from_fn(|_| fields.next())
        else {
            bail!("Invalid commit metadata for {id}.");
        };
        if parents.is_empty() {
            self.require_full_history()?;
        }
        let parents = std::str::from_utf8(parents)?;
        let parents =
            parents.split_ascii_whitespace().map(|id| rewritten.get(id).map_or(id, String::as_str));
        let file = payload(message.unwrap_or(original))?;
        let output = git_command(self.root())
            .args(["-c", "i18n.commitEncoding=UTF-8", "commit-tree"])
            .arg(OsStr::from_bytes(tree))
            .args(parents.flat_map(|id| ["-p", id]))
            .args(sign.then_some("-S"))
            .arg("-F")
            .arg(file.path())
            .env("GIT_AUTHOR_NAME", OsStr::from_bytes(author))
            .env("GIT_AUTHOR_EMAIL", OsStr::from_bytes(email))
            .env("GIT_AUTHOR_DATE", OsStr::from_bytes(date))
            .output()
            .context("Could not run Git")?;
        Ok(text(&finish(output, false)?).trim_end().to_owned())
    }

    fn sign_rewritten_commits(&self) -> Result<bool> {
        let output = command(self.root(), ["config", "--get", "--type=bool", "commit.gpgsign"])?;
        if output.status.code() == Some(1) && output.stderr.is_empty() {
            return Ok(false);
        }
        Ok(finish(output, false)? == b"true\n")
    }
}
