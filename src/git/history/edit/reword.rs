use std::{collections::HashMap, ffi::OsStr};

use anyhow::{Context, Result, bail, ensure};

use crate::git::{Repository, finish, git_os_str, stdin_file, text};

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
            let commit = self.rewrite_commit(id, &rewritten, message, None, sign)?;
            rewritten.insert(id, commit);
        }
        rewritten.remove(head).context("No commits to rewrite.")
    }

    pub(super) fn rewrite_commit(
        &self,
        id: &str,
        rewritten: &HashMap<&str, String>,
        message: Option<&[u8]>,
        new_tree: Option<&str>,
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
        let file = stdin_file(message.unwrap_or(original))?;
        let args = ["-c", "i18n.commitEncoding=UTF-8", "commit-tree"]
            .map(OsStr::new)
            .into_iter()
            .chain([git_os_str(new_tree.map_or(tree, str::as_bytes))?])
            .chain(parents.flat_map(|id| ["-p", id]).map(OsStr::new))
            .chain(sign.then_some(OsStr::new("-S")))
            .chain(["-F", "-"].map(OsStr::new));
        let env = [
            ("GIT_AUTHOR_NAME", git_os_str(author)?),
            ("GIT_AUTHOR_EMAIL", git_os_str(email)?),
            ("GIT_AUTHOR_DATE", git_os_str(date)?),
        ];
        let output = self.output_with(args, Some(file), &env)?;
        Ok(text(&finish(output, false)?).trim_end().to_owned())
    }

    pub(super) fn sign_rewritten_commits(&self) -> Result<bool> {
        let output = self.output(["config", "--get", "--type=bool", "commit.gpgsign"])?;
        if output.status.code() == Some(1) && output.stderr.is_empty() {
            return Ok(false);
        }
        Ok(finish(output, false)? == b"true\n")
    }
}
