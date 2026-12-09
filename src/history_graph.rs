use std::collections::HashSet;

use crate::git::CommitSummary;

#[derive(Debug, PartialEq, Eq)]
pub struct GraphRow {
    pub node: usize,
    pub incoming: Vec<usize>,
    pub through: Vec<usize>,
    pub outgoing: Vec<usize>,
}

impl GraphRow {
    pub fn rightmost_lane(&self) -> usize {
        self.incoming
            .iter()
            .chain(&self.through)
            .chain(&self.outgoing)
            .copied()
            .fold(self.node, usize::max)
    }
}

#[derive(PartialEq, Eq)]
pub struct HistoryGraph {
    pub rows: Vec<GraphRow>,
    pub lanes: usize,
    pub head: Option<usize>,
}

impl HistoryGraph {
    pub fn new(commits: &[CommitSummary], head_id: Option<&str>) -> Self {
        Self::build(commits, head_id, |_| true)
    }

    pub fn visible(commits: &[CommitSummary], head_id: Option<&str>) -> Self {
        let visible: HashSet<_> = commits.iter().map(CommitSummary::id).collect();
        Self::build(commits, head_id, |parent| visible.contains(parent))
    }

    fn build(
        commits: &[CommitSummary],
        head_id: Option<&str>,
        keep_parent: impl Fn(&str) -> bool,
    ) -> Self {
        let head = head_id.and_then(|id| commits.iter().position(|commit| commit.id() == id));
        let mut lanes = vec![head.and(head_id)];
        let mut rows = vec![GraphRow {
            node: 0,
            incoming: Vec::new(),
            through: Vec::new(),
            outgoing: head.map(|_| 0).into_iter().collect(),
        }];
        rows.extend(commits.iter().map(|commit| commit_row(commit, &mut lanes, &keep_parent)));
        Self { rows, lanes: lanes.len(), head }
    }
}

fn commit_row<'a>(
    commit: &'a CommitSummary,
    lanes: &mut Vec<Option<&'a str>>,
    keep_parent: impl Fn(&str) -> bool,
) -> GraphRow {
    let mut incoming = Vec::new();
    let mut through = Vec::new();
    for (lane, target) in lanes.iter_mut().enumerate() {
        match *target {
            Some(id) if id == commit.id() => {
                incoming.push(lane);
                *target = None;
            }
            Some(_) => through.push(lane),
            None => {}
        }
    }

    let node = incoming.first().copied().unwrap_or_else(|| vacant_lane(lanes));
    // Keep each branch in its own lane until it actually reaches the shared parent.
    let outgoing = commit
        .parents
        .iter()
        .enumerate()
        .filter(|(_, parent)| keep_parent(parent))
        .map(|(index, parent)| {
            let lane = if index == 0 { node } else { vacant_lane(lanes) };
            lanes[lane] = Some(parent);
            lane
        })
        .collect();
    GraphRow { node, incoming, through, outgoing }
}

fn vacant_lane(lanes: &mut Vec<Option<&str>>) -> usize {
    lanes.iter().position(Option::is_none).unwrap_or_else(|| {
        lanes.push(None);
        lanes.len() - 1
    })
}
