mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{commit, history_of};
use fluxio_core::{Commit, Graph, Tips};

/// Main line where every 5th commit merges a 3-commit branch, plus 30 branches left open.
fn synthetic_history(target: usize) -> Vec<Commit> {
    let mut commits = Vec::with_capacity(target);
    let mut time = 0i64;
    let mut tick = || {
        time += 1;
        time
    };
    commits.push(commit("m0", &[], tick()));
    let mut main = String::from("m0");
    let mut n = 0usize;
    while commits.len() < target {
        n += 1;
        let next = format!("m{n}");
        if n.is_multiple_of(5) {
            let base = main.clone();
            let mut tip = base.clone();
            for j in 0..3 {
                let id = format!("b{n}_{j}");
                commits.push(commit(&id, &[&tip], tick()));
                tip = id;
            }
            commits.push(commit(&next, &[&main, &tip], tick()));
        } else {
            commits.push(commit(&next, &[&main], tick()));
        }
        if n.is_multiple_of(1000) && n / 1000 <= 30 {
            commits.push(commit(&format!("open{n}"), &[&main], tick()));
        }
        main = next;
    }
    commits
}

#[test]
#[ignore = "run with `make perf` (release build)"]
fn order_and_layout_of_50k_commits_under_500ms() {
    let history = synthetic_history(50_000);
    let start = Instant::now();
    let ordered = Arc::new(history_of(&history));
    let graph = Graph::new(ordered.clone(), Tips::default());
    let elapsed = start.elapsed();
    assert_eq!(graph.len(), ordered.len());
    assert!(elapsed < Duration::from_millis(500), "took {elapsed:?}");
}
