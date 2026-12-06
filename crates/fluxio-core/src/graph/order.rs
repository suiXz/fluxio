use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::commit::{Commit, CommitId};

/// Display order: children before parents, newest committer date first otherwise.
pub fn order_commits(commits: Vec<Commit>) -> Vec<Commit> {
    let mut index: HashMap<CommitId, usize> = HashMap::with_capacity(commits.len());
    let mut unique: Vec<Commit> = Vec::with_capacity(commits.len());
    for commit in commits {
        if !index.contains_key(&commit.id) {
            index.insert(commit.id.clone(), unique.len());
            unique.push(commit);
        }
    }

    let mut pending_children = vec![0usize; unique.len()];
    for commit in &unique {
        for parent in &commit.parents {
            if let Some(&p) = index.get(parent) {
                pending_children[p] += 1;
            }
        }
    }

    let key = |i: usize, c: &Commit| (c.committer.time.seconds, Reverse(i));
    let mut ready: BinaryHeap<(i64, Reverse<usize>)> = unique
        .iter()
        .enumerate()
        .filter(|(i, _)| pending_children[*i] == 0)
        .map(|(i, c)| key(i, c))
        .collect();

    let mut order = Vec::with_capacity(unique.len());
    while let Some((_, Reverse(i))) = ready.pop() {
        order.push(i);
        for parent in &unique[i].parents {
            if let Some(&p) = index.get(parent) {
                pending_children[p] -= 1;
                if pending_children[p] == 0 {
                    ready.push(key(p, &unique[p]));
                }
            }
        }
    }

    let mut slots: Vec<Option<Commit>> = unique.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}
