use super::row::{GraphRow, Segment};
use crate::commit::{Commit, CommitId};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Lane {
    /// Empty; may take a commit from row `reusable_from` on.
    Free { reusable_from: usize },
    /// Kept for HEAD's commit until it shows up; never drawn before that.
    Reserved(CommitId),
    /// Expects this commit in a lower row.
    Active(CommitId),
}

impl Lane {
    fn expects(&self, id: &CommitId) -> bool {
        matches!(self, Lane::Reserved(x) | Lane::Active(x) if x == id)
    }
}

/// Assigns lanes row by row, so the first rows can be shown before the whole history is laid out.
#[derive(Clone, Debug, Default)]
pub struct GraphBuilder {
    lanes: Vec<Lane>,
    row: usize,
    /// Commit kept in lane 0 before HEAD's; nothing sits on it but its own line.
    pinned: Option<CommitId>,
}

impl GraphBuilder {
    /// HEAD's commit, when given, is kept in lane 0.
    pub fn new(head: Option<&CommitId>) -> Self {
        Self {
            lanes: head
                .map(|h| vec![Lane::Reserved(h.clone())])
                .unwrap_or_default(),
            ..Self::default()
        }
    }

    /// `pinned`, a commit of the history, and its first parents have lane 0; HEAD has the next one.
    pub fn pinned(pinned: &CommitId, head: Option<&CommitId>) -> Self {
        let next = head.filter(|head| *head != pinned);
        let kept = [pinned].into_iter().chain(next).cloned();
        Self {
            lanes: kept.map(Lane::Reserved).collect(),
            // On the branch checked out, what sits on it is its own: the uncommitted changes, say.
            pinned: (head != Some(pinned)).then(|| pinned.clone()),
            ..Self::default()
        }
    }

    /// Lays out the next commit; commits must come in display order.
    pub fn push(&mut self, id: &CommitId, parents: &[CommitId]) -> GraphRow {
        let row = self.row;
        self.row += 1;
        let mut unique_parents: Vec<&CommitId> = Vec::with_capacity(parents.len());
        for parent in parents {
            if !unique_parents.contains(&parent) {
                unique_parents.push(parent);
            }
        }

        let matching: Vec<usize> = (0..self.lanes.len())
            .filter(|&i| self.lanes[i].expects(id))
            .collect();
        let mut segments: Vec<Segment> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, lane)| matches!(lane, Lane::Active(x) if x != id))
            .map(|(lane, _)| Segment::Through { lane })
            .collect();
        let node = match matching.first() {
            Some(&lane) => lane,
            None => self
                .head_lane_for(unique_parents.first().copied())
                .unwrap_or_else(|| self.free_lane(row)),
        };
        let has_incoming = matches!(&self.lanes[node], Lane::Active(x) if x == id);

        for &lane in matching.iter().filter(|&&lane| lane != node) {
            if matches!(self.lanes[lane], Lane::Active(_)) {
                segments.push(Segment::ToNode { from_lane: lane });
            }
            self.lanes[lane] = Lane::Free {
                reusable_from: row + 1,
            };
        }

        let has_outgoing = !unique_parents.is_empty();
        match unique_parents.split_first() {
            // A root ends its lane: an unrelated commit right below would look like its parent.
            None => {
                self.lanes[node] = Lane::Free {
                    reusable_from: row + 2,
                }
            }
            Some((first, extra)) => {
                self.lanes[node] = Lane::Active((*first).clone());
                for parent in extra {
                    let target = (0..self.lanes.len())
                        .find(|&k| k != node && self.lanes[k].expects(parent))
                        .unwrap_or_else(|| self.free_lane(row));
                    self.lanes[target] = Lane::Active((*parent).clone());
                    segments.push(Segment::FromNode { to_lane: target });
                }
            }
        }

        while matches!(self.lanes.last(), Some(Lane::Free { reusable_from }) if *reusable_from <= row + 1)
        {
            self.lanes.pop();
        }
        segments.sort();
        GraphRow {
            lane: node,
            has_incoming,
            has_outgoing,
            segments,
        }
    }

    /// The lane kept for HEAD, when this new tip sits right on HEAD's commit (a stash, say).
    fn head_lane_for(&self, first_parent: Option<&CommitId>) -> Option<usize> {
        let parent = first_parent.filter(|parent| self.pinned.as_ref() != Some(*parent))?;
        self.lanes
            .iter()
            .position(|lane| matches!(lane, Lane::Reserved(x) if x == parent))
    }

    /// First lane free at row `row`, or a new lane at the end.
    fn free_lane(&mut self, row: usize) -> usize {
        let free = self
            .lanes
            .iter()
            .position(|lane| matches!(lane, Lane::Free { reusable_from } if *reusable_from <= row));
        free.unwrap_or_else(|| {
            self.lanes.push(Lane::Free { reusable_from: 0 });
            self.lanes.len() - 1
        })
    }
}

/// Lays out a whole history given in display order.
pub fn layout(commits: &[Commit], head: Option<&CommitId>) -> Vec<GraphRow> {
    let mut builder = GraphBuilder::new(head);
    commits
        .iter()
        .map(|c| builder.push(&c.id, &c.parents))
        .collect()
}
