use std::collections::BTreeSet;

use super::{HistoryBranch, RefGroup, Reference, branch_namespace};

pub enum RefScope {
    Group,
    Remote(String),
    Branch(String),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    pub hidden: BTreeSet<String>,
    pub search: Option<BranchSearch>,
    pub through: Option<(&'static str, String)>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct BranchSearch {
    pub branch: HistoryBranch,
    pub query: String,
}

impl BranchSearch {
    pub(super) fn grep_args(&self) -> [String; 3] {
        ["--fixed-strings".into(), "--regexp-ignore-case".into(), format!("--grep={}", self.query)]
    }
}

impl HistoryFilter {
    pub fn hide(&mut self, branches: impl IntoIterator<Item = HistoryBranch>) {
        self.hidden.extend(branches.into_iter().map(|branch| branch.reference()));
    }

    pub fn show_all(&mut self) {
        self.hidden.clear();
    }

    pub fn has_hidden(&self) -> bool {
        !self.hidden.is_empty()
    }

    pub fn is_hidden(&self, group: &RefGroup, reference: &Reference) -> bool {
        is_hidden(&self.hidden, group.remote(), reference)
    }

    pub fn toggle_visibility(&mut self, group: &RefGroup, scope: &RefScope) {
        let Some(remote) = group.remote() else { return };
        let namespace = branch_namespace(remote);
        let refs: Vec<_> = group
            .refs
            .iter()
            .filter(|reference| match scope {
                RefScope::Group => true,
                RefScope::Remote(name) => {
                    remote
                        && reference.name.split_once('/').is_some_and(|(remote, _)| remote == name)
                }
                RefScope::Branch(name) => &reference.name == name,
            })
            .map(|reference| format!("{namespace}{}", reference.name))
            .collect();
        if refs.iter().any(|reference| !self.hidden.contains(reference)) {
            self.hidden.extend(refs);
        } else {
            for reference in refs {
                self.hidden.remove(&reference);
            }
        }
    }

    pub fn filter_locations(&self, groups: &mut [RefGroup]) {
        for group in groups {
            let remote = group.remote();
            group.refs.retain(|reference| !is_hidden(&self.hidden, remote, reference));
        }
    }
}

fn is_hidden(hidden: &BTreeSet<String>, remote: Option<bool>, reference: &Reference) -> bool {
    remote.is_some_and(|remote| {
        hidden.contains(&format!("{}{}", branch_namespace(remote), reference.name))
    })
}
