mod common;

use std::collections::BTreeSet;

use common::{arb_history, order_commits};
use fluxio_core::{Commit, CommitId, GraphRow, Segment, layout};
use proptest::prelude::*;

fn bottom(row: &GraphRow) -> BTreeSet<usize> {
    let mut lanes: BTreeSet<usize> = row
        .segments
        .iter()
        .filter_map(|s| match *s {
            Segment::Through { lane } | Segment::FromNode { to_lane: lane } => Some(lane),
            Segment::ToNode { .. } => None,
        })
        .collect();
    if row.has_outgoing {
        lanes.insert(row.lane);
    }
    lanes
}

fn top(row: &GraphRow) -> BTreeSet<usize> {
    let mut lanes: BTreeSet<usize> = row
        .segments
        .iter()
        .filter_map(|s| match *s {
            Segment::Through { lane } | Segment::ToNode { from_lane: lane } => Some(lane),
            Segment::FromNode { .. } => None,
        })
        .collect();
    if row.has_incoming {
        lanes.insert(row.lane);
    }
    lanes
}

fn through_lanes(row: &GraphRow) -> Vec<usize> {
    row.segments
        .iter()
        .filter_map(|s| match *s {
            Segment::Through { lane } => Some(lane),
            _ => None,
        })
        .collect()
}

fn laid_out(
    history: Vec<Commit>,
    head_pick: Option<prop::sample::Index>,
) -> (Vec<Commit>, Vec<GraphRow>) {
    let ordered = order_commits(history);
    let head: Option<CommitId> = head_pick.map(|i| ordered[i.index(ordered.len())].id.clone());
    let rows = layout(&ordered, head.as_ref());
    (ordered, rows)
}

proptest! {
    #[test]
    fn rows_are_continuous(history in arb_history(true), head in any::<Option<prop::sample::Index>>()) {
        let (_, rows) = laid_out(history, head);
        for pair in rows.windows(2) {
            prop_assert_eq!(bottom(&pair[0]), top(&pair[1]));
        }
    }

    #[test]
    fn outgoing_edges_match_distinct_parents(history in arb_history(true), head in any::<Option<prop::sample::Index>>()) {
        let (ordered, rows) = laid_out(history, head);
        for (commit, row) in ordered.iter().zip(&rows) {
            let distinct: BTreeSet<&CommitId> = commit.parents.iter().collect();
            let from_node = row.segments.iter().filter(|s| matches!(s, Segment::FromNode { .. })).count();
            prop_assert_eq!(usize::from(row.has_outgoing) + from_node, distinct.len());
        }
    }

    #[test]
    fn node_lane_is_never_a_through_lane(history in arb_history(true), head in any::<Option<prop::sample::Index>>()) {
        let (_, rows) = laid_out(history, head);
        for row in &rows {
            prop_assert!(!through_lanes(row).contains(&row.lane));
        }
    }

    #[test]
    fn through_lanes_are_unique(history in arb_history(true), head in any::<Option<prop::sample::Index>>()) {
        let (_, rows) = laid_out(history, head);
        for row in &rows {
            let lanes = through_lanes(row);
            let unique: BTreeSet<usize> = lanes.iter().copied().collect();
            prop_assert_eq!(unique.len(), lanes.len());
        }
    }
}
