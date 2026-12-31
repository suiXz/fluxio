mod common;

use std::collections::{HashMap, HashSet};

use common::{arb_history, commit, ids, order_commits};
use fluxio_core::CommitId;
use proptest::prelude::*;

#[test]
fn short_id_has_seven_chars() {
    assert_eq!(CommitId::new("0123456789abcdef").short(), "0123456");
    assert_eq!(CommitId::new("abc").short(), "abc");
}

#[test]
fn children_come_before_parents_even_with_older_dates() {
    let out = order_commits(vec![commit("a", &[], 10), commit("b", &["a"], 5)]);
    assert_eq!(ids(&out), ["b", "a"]);
}

#[test]
fn branches_are_interleaved_by_date() {
    let out = order_commits(vec![
        commit("a1", &[], 1),
        commit("a2", &["a1"], 3),
        commit("b1", &["a1"], 2),
        commit("b2", &["b1"], 4),
    ]);
    assert_eq!(ids(&out), ["b2", "a2", "b1", "a1"]);
}

#[test]
fn equal_dates_follow_the_hashes_whatever_the_order_of_reading() {
    let (x, y) = (commit("x", &[], 1), commit("y", &[], 1));
    assert_eq!(ids(&order_commits(vec![x.clone(), y.clone()])), ["x", "y"]);
    assert_eq!(ids(&order_commits(vec![y, x])), ["x", "y"]);
}

#[test]
fn duplicates_are_kept_once() {
    let out = order_commits(vec![commit("a", &[], 1), commit("a", &[], 1)]);
    assert_eq!(ids(&out), ["a"]);
}

#[test]
fn parents_outside_the_list_are_ignored() {
    let out = order_commits(vec![commit("b", &["zz"], 2)]);
    assert_eq!(ids(&out), ["b"]);
}

proptest! {
    #[test]
    fn order_is_a_permutation_with_children_first(history in arb_history(false)) {
        let input: HashSet<String> = history.iter().map(|c| c.id.as_str().to_owned()).collect();
        let out = order_commits(history.clone());

        let output: Vec<&str> = ids(&out);
        prop_assert_eq!(output.len(), input.len());
        prop_assert_eq!(output.iter().map(|s| (*s).to_owned()).collect::<HashSet<_>>(), input);

        let position: HashMap<&str, usize> = output.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        for c in &out {
            for p in &c.parents {
                if let Some(&parent_pos) = position.get(p.as_str()) {
                    prop_assert!(position[c.id.as_str()] < parent_pos);
                }
            }
        }
    }
}
