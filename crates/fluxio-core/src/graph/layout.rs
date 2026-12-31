use super::row::{GraphRow, Segment};
use crate::commit::{Commit, CommitId};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Lane<Id> {
    /// Empty; may take a commit from row `reusable_from` on.
    Free { reusable_from: u32 },
    /// Kept for HEAD's commit until it shows up; never drawn before that.
    Reserved(Id),
    /// Expects this commit in a lower row.
    Active(Id),
}

impl<Id: PartialEq> Lane<Id> {
    fn expects(&self, id: &Id) -> bool {
        matches!(self, Lane::Reserved(x) | Lane::Active(x) if x == id)
    }
}

/// Assigns lanes row by row, so the first rows can be shown before the whole history is laid out.
/// Commits are told apart by `Id`: their hash, or a number when there are many.
#[derive(Clone, Debug)]
pub struct GraphBuilder<Id = CommitId> {
    lanes: Vec<Lane<Id>>,
    row: u32,
    /// Commit kept in lane 0 before HEAD's; nothing sits on it but its own line.
    pinned: Option<Id>,
}

impl<Id: Clone + PartialEq> GraphBuilder<Id> {
    /// HEAD's commit, when given, is kept in lane 0.
    pub fn new(head: Option<&Id>) -> Self {
        Self {
            lanes: head.cloned().map(Lane::Reserved).into_iter().collect(),
            row: 0,
            pinned: None,
        }
    }

    /// `pinned`, a commit of the history, and its first parents have lane 0; HEAD has the next one.
    pub fn pinned(pinned: &Id, head: Option<&Id>) -> Self {
        let next = head.filter(|head| *head != pinned);
        let kept = [pinned].into_iter().chain(next).cloned();
        Self {
            lanes: kept.map(Lane::Reserved).collect(),
            row: 0,
            // On the branch checked out, what sits on it is its own: the uncommitted changes, say.
            pinned: (head != Some(pinned)).then(|| pinned.clone()),
        }
    }

    /// Lays out the next commit; commits must come in display order.
    pub fn push(&mut self, id: &Id, parents: &[Id]) -> GraphRow {
        let mut segments = Vec::new();
        let (lane, has_incoming) = self.place(id, parents, |segment| segments.push(segment));
        segments.sort();
        GraphRow {
            lane,
            has_incoming,
            has_outgoing: !parents.is_empty(),
            segments,
        }
    }

    /// As `push`, but only gives the lane of the commit and the width of its row.
    pub(super) fn pass(&mut self, id: &Id, parents: &[Id]) -> (usize, usize) {
        let mut last = 0;
        let (lane, _) = self.place(id, parents, |segment| last = last.max(segment.lane()));
        (lane, last.max(lane) + 1)
    }

    /// Gives the lane of the next commit, and whether a line comes into it from above.
    fn place(&mut self, id: &Id, parents: &[Id], mut draw: impl FnMut(Segment)) -> (usize, bool) {
        let row = self.row;
        self.row += 1;
        let mut expecting = None;
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            let is_active = matches!(lane, Lane::Active(_));
            if !lane.expects(id) {
                if is_active {
                    draw(Segment::Through { lane: i });
                }
            } else if expecting.is_none() {
                expecting = Some((i, is_active));
            } else {
                if is_active {
                    draw(Segment::ToNode { from_lane: i });
                }
                *lane = Lane::Free {
                    reusable_from: row + 1,
                };
            }
        }
        let (node, has_incoming) = expecting.unwrap_or_else(|| {
            let lane = self.head_lane_for(parents.first());
            (lane.unwrap_or_else(|| self.free_lane(row)), false)
        });

        match parents.split_first() {
            // A root ends its lane: an unrelated commit right below would look like its parent.
            None => {
                self.lanes[node] = Lane::Free {
                    reusable_from: row + 2,
                }
            }
            Some((first, extra)) => {
                self.lanes[node] = Lane::Active(first.clone());
                for (i, parent) in extra.iter().enumerate() {
                    if parents[..=i].contains(parent) {
                        continue;
                    }
                    let target = (0..self.lanes.len())
                        .find(|&k| k != node && self.lanes[k].expects(parent))
                        .unwrap_or_else(|| self.free_lane(row));
                    self.lanes[target] = Lane::Active(parent.clone());
                    draw(Segment::FromNode { to_lane: target });
                }
            }
        }

        while matches!(self.lanes.last(), Some(Lane::Free { reusable_from }) if *reusable_from <= row + 1)
        {
            self.lanes.pop();
        }
        (node, has_incoming)
    }

    /// The lane kept for HEAD, when this new tip sits right on HEAD's commit (a stash, say).
    fn head_lane_for(&self, first_parent: Option<&Id>) -> Option<usize> {
        let parent = first_parent.filter(|parent| self.pinned.as_ref() != Some(*parent))?;
        self.lanes
            .iter()
            .position(|lane| matches!(lane, Lane::Reserved(x) if x == parent))
    }

    /// First lane free at row `row`, or a new lane at the end.
    fn free_lane(&mut self, row: u32) -> usize {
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
