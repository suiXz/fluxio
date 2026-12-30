#![allow(dead_code, unused_imports)]

use std::ops::Range;

use fluxio_core::{Commit, CommitId, Signature, Timestamp};
use proptest::prelude::*;

pub fn commit(id: &str, parents: &[&str], time: i64) -> Commit {
    let signature = Signature {
        name: "Test".into(),
        email: "test@example.test".into(),
        time: Timestamp {
            seconds: time,
            offset_minutes: 0,
        },
    };
    Commit {
        id: CommitId::new(id),
        parents: parents.iter().map(|p| CommitId::new(*p)).collect(),
        author: signature.clone(),
        committer: signature,
        summary: id.into(),
    }
}

pub fn ids(commits: &[Commit]) -> Vec<&str> {
    commits.iter().map(|c| c.id.as_str()).collect()
}

/// Random DAG: commit `i` gets 0 to 3 parents among older commits, plus an optional missing parent.
pub fn arb_history(with_missing: bool) -> impl Strategy<Value = Vec<Commit>> {
    arb_history_of(with_missing, 1..150)
}

/// The same with this many commits.
pub fn arb_history_of(
    with_missing: bool,
    commits: Range<usize>,
) -> impl Strategy<Value = Vec<Commit>> {
    let node = (
        prop::collection::vec(any::<prop::sample::Index>(), 0..4),
        0i64..1000,
        prop::bool::weighted(if with_missing { 0.1 } else { 0.0 }),
    );
    prop::collection::vec(node, commits).prop_map(|nodes| {
        nodes
            .into_iter()
            .enumerate()
            .map(|(i, (picks, time, missing))| {
                let mut parents: Vec<String> = if i == 0 {
                    Vec::new()
                } else {
                    picks.iter().map(|p| format!("c{}", p.index(i))).collect()
                };
                if missing {
                    parents.push(format!("missing-{i}"));
                }
                let refs: Vec<&str> = parents.iter().map(String::as_str).collect();
                commit(&format!("c{i}"), &refs, time)
            })
            .collect()
    })
}
