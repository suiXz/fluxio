mod common;

use std::sync::Arc;

use common::{arb_history, arb_history_of, commit, history_of, listing_of, order_commits};
use fluxio_core::{Commit, CommitId, Graph, GraphBuilder, GraphRow, History, Tips};
use proptest::prelude::*;

fn graph(commits: &[Commit], tips: Tips) -> Graph {
    Graph::new(Arc::new(history_of(commits)), tips)
}

/// Every row laid out in one go, the one of the uncommitted changes first.
fn in_one_go(commits: &[Commit], tips: Tips) -> (Option<GraphRow>, Vec<GraphRow>) {
    let mut builder = match tips.pinned {
        Some(pinned) => GraphBuilder::pinned(pinned, tips.head),
        None => GraphBuilder::new(tips.head),
    };
    let working = tips.working.then(|| {
        let parent = tips.head.filter(|id| commits.iter().any(|c| c.id == **id));
        let parents = parent.map(std::slice::from_ref).unwrap_or_default();
        builder.push(&CommitId::new(""), parents)
    });
    let rows = commits.iter().map(|c| builder.push(&c.id, &c.parents));
    (working, rows.collect())
}

fn assert_same(commits: &[Commit], tips: Tips) -> Result<(), TestCaseError> {
    let graph = graph(commits, tips);
    let (working, rows) = in_one_go(commits, tips);
    prop_assert_eq!(graph.len(), commits.len());
    prop_assert_eq!(graph.working(), working.as_ref());
    prop_assert_eq!(&graph.rows(0..commits.len()), &rows);
    let widths = rows.iter().chain(&working).map(GraphRow::width);
    prop_assert_eq!(graph.width(), widths.max().unwrap_or(0));
    for (i, row) in rows.iter().enumerate() {
        prop_assert_eq!(graph.lane(i), row.lane);
    }
    Ok(())
}

proptest! {
    #[test]
    fn it_draws_what_one_go_draws(
        history in arb_history(true),
        head in any::<Option<prop::sample::Index>>(),
        pinned in any::<Option<prop::sample::Index>>(),
        working in any::<bool>(),
    ) {
        let commits = order_commits(history);
        let id = |pick: prop::sample::Index| &commits[pick.index(commits.len())].id;
        let tips = Tips { head: head.map(id), pinned: pinned.map(id), working, folded: false };
        assert_same(&commits, tips)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn any_part_of_a_long_history_is_drawn_alone(
        history in arb_history_of(true, 520..800),
        parts in prop::collection::vec((any::<prop::sample::Index>(), 0usize..300), 8),
    ) {
        let commits = order_commits(history);
        let tips = Tips { head: Some(&commits[3].id), ..Tips::default() };
        assert_same(&commits, tips)?;
        let (graph, (_, rows)) = (graph(&commits, tips), in_one_go(&commits, tips));
        for (start, len) in parts {
            let start = start.index(commits.len());
            let end = (start + len).min(commits.len());
            prop_assert_eq!(graph.rows(start..end), &rows[start..end]);
        }
    }
}

#[test]
fn rows_past_the_end_are_left_out() {
    let commits = [commit("b", &["a"], 2), commit("a", &[], 1)];
    let graph = graph(&commits, Tips::default());
    assert_eq!(graph.rows(1..60).len(), 1);
    assert!(graph.rows(2..60).is_empty());
    assert!(graph.rows(7..9).is_empty());
}

#[test]
fn an_empty_history_has_no_row() {
    let graph = graph(&[], Tips::default());
    assert!(graph.is_empty() && graph.rows(0..9).is_empty());
    assert_eq!((graph.len(), graph.width()), (0, 0));
}

#[test]
fn a_head_out_of_the_history_keeps_its_lane() {
    let commits = [commit("b", &["a"], 2), commit("a", &["far"], 1)];
    let (head, far) = (CommitId::new("hidden"), CommitId::new("far"));
    for id in [&head, &far] {
        let tips = Tips {
            head: Some(id),
            working: true,
            ..Tips::default()
        };
        assert_same(&commits, tips).unwrap();
    }
}

proptest! {
    #[test]
    fn the_most_recent_commits_are_drawn_as_in_the_whole(
        history in arb_history(true),
        head in any::<Option<prop::sample::Index>>(),
        pinned in any::<Option<prop::sample::Index>>(),
        working in any::<bool>(),
        count in any::<prop::sample::Index>(),
    ) {
        let commits = order_commits(history);
        let count = count.index(commits.len()) + 1;
        let id = |pick: prop::sample::Index| &commits[pick.index(commits.len())].id;
        let tips = Tips { head: head.map(id), pinned: pinned.map(id), working, folded: false };
        let whole = graph(&commits, tips);
        let recent = History::most_recent(&listing_of(&commits), count);
        let recent = Graph::new(Arc::new(recent), tips);
        prop_assert_eq!(recent.rows(0..count), whole.rows(0..count));
        prop_assert_eq!(recent.working(), whole.working());
    }
}

#[test]
fn a_folded_merge_has_no_line_to_what_is_left_out() {
    let commits = [
        commit("m", &["b", "gone"], 3),
        commit("b", &["a"], 2),
        commit("a", &[], 1),
    ];
    let of = |folded| {
        let tips = Tips {
            folded,
            ..Tips::default()
        };
        graph(&commits, tips)
    };
    assert_eq!(of(false).width(), 2);
    let folded = of(true);
    assert_eq!(folded.width(), 1);
    assert!(folded.rows(0..3).iter().all(|row| row.segments.is_empty()));
}
