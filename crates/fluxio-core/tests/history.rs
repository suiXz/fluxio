mod common;

use std::collections::HashSet;

use common::{arb_history, commit, history_of, listing_of};
use fluxio_core::{CommitId, History};
use proptest::prelude::*;

proptest! {
    #[test]
    fn it_gives_back_what_it_was_given(commits in arb_history(true)) {
        let history = history_of(&commits);
        prop_assert_eq!(history.len(), commits.len());
        for commit in &commits {
            let row = history.row_of(&commit.id).unwrap();
            prop_assert_eq!(&history.id(row), &commit.id);
            prop_assert_eq!(history.time(row), commit.committer.time.seconds);
            let parents = history.parents(row).iter().map(|n| history.id(*n as usize));
            prop_assert_eq!(&parents.collect::<Vec<_>>(), &commit.parents);
            let known: Vec<usize> = commit.parents.iter().filter_map(|p| history.row_of(p)).collect();
            prop_assert_eq!(history.parent_rows(row).collect::<Vec<_>>(), known);
        }
    }

    #[test]
    fn a_part_keeps_its_order_and_its_parents(
        commits in arb_history(true),
        tip in any::<prop::sample::Index>(),
    ) {
        let history = history_of(&commits);
        let keep = history.reached([tip.index(history.len())]);
        let part = history.only(&keep);
        let kept: Vec<usize> = (0..history.len()).filter(|row| keep[*row]).collect();
        prop_assert_eq!(part.len(), kept.len());
        for (row, old) in kept.into_iter().enumerate() {
            prop_assert_eq!(part.id(row), history.id(old));
            let names = |h: &fluxio_core::History, row| {
                h.parents(row).iter().map(|n| h.id(*n as usize)).collect::<Vec<_>>()
            };
            prop_assert_eq!(names(&part, row), names(&history, old));
        }
    }
}

#[test]
fn a_commit_that_is_not_there_has_no_row() {
    let history = history_of(&[commit("b", &["a"], 1)]);
    assert_eq!(history.row_of(&CommitId::new("b")), Some(0));
    // A parent that is missing has a name, and no row.
    assert_eq!(history.row_of(&CommitId::new("a")), None);
    assert_eq!(history.first_parent(0), None);
    assert_eq!(history.id_str(history.parents(0)[0] as usize), "a");
}

#[test]
fn hashes_with_the_same_start_are_told_apart() {
    let ids: Vec<String> = (0..50).map(|i| format!("0123456789{i:02}")).collect();
    let commits: Vec<_> = ids.iter().map(|id| commit(id, &[], 1)).collect();
    let history = history_of(&commits);
    let rows: HashSet<_> = ids
        .iter()
        .map(|id| history.row_of(&CommitId::new(id.as_str())))
        .collect();
    assert_eq!(rows.len(), 50);
    assert!(!rows.contains(&None));
}

#[test]
fn the_most_recent_commits_are_the_first_ones_of_the_whole() {
    // `d` and `e` have the same date; `a` is not read yet.
    let whole = [
        commit("d", &["c"], 4),
        commit("e", &["b"], 4),
        commit("c", &["b"], 3),
        commit("b", &["a"], 2),
        commit("a", &[], 1),
    ];
    let recent = History::most_recent(&listing_of(&whole[..4]), 3);
    let whole = history_of(&whole);
    assert!(recent.is_partial() && !whole.is_partial());
    assert_eq!((recent.len(), whole.len()), (3, 5));
    for row in 0..3 {
        assert_eq!(recent.id(row), whole.id(row));
    }
    assert!(recent.only(&[true, true, false]).is_partial());
}
