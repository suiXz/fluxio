//! Prints the commit graph of a repository as text, with load timings on stderr.
//!
//! Usage: graph <repo> [--limit N]

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use fluxio_core::{CommitId, Graph, RepositoryReader, Tips, render_ascii};
use fluxio_git::GixRepository;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next().map(PathBuf::from) else {
        eprintln!("usage: graph <repo> [--limit N]");
        return ExitCode::FAILURE;
    };
    let limit = match (args.next().as_deref(), args.next()) {
        (Some("--limit"), Some(n)) => n.parse().unwrap_or(40),
        _ => 40,
    };

    let start = Instant::now();
    let repo = match GixRepository::open(&path) {
        Ok(repo) => repo,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let (head, refs, history) = match (repo.head(), repo.refs(), repo.history()) {
        (Ok(head), Ok(refs), Ok(history)) => (head, refs, Arc::new(history)),
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let read = start.elapsed();

    let tips = Tips {
        head: head.target(),
        ..Tips::default()
    };
    let graph = Graph::new(history.clone(), tips);
    let total = start.elapsed();

    let mut decorations: HashMap<&CommitId, Vec<&str>> = HashMap::new();
    for git_ref in &refs {
        decorations
            .entry(&git_ref.target)
            .or_default()
            .push(&git_ref.name);
    }
    let shown = 0..limit.min(history.len());
    let ids: Vec<CommitId> = shown.clone().map(|row| history.id(row)).collect();
    let commits = repo.texts().read(&ids).into_iter().flatten();
    let labels: Vec<String> = commits
        .map(|c| match decorations.get(&c.id) {
            Some(names) => format!("{} {} ({})", c.id.short(), c.summary, names.join(", ")),
            None => format!("{} {}", c.id.short(), c.summary),
        })
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    print!("{}", render_ascii(&graph.rows(shown), &labels));

    eprintln!(
        "commits={} lanes_max={} read={}ms total={}ms",
        history.len(),
        graph.width(),
        read.as_millis(),
        total.as_millis(),
    );
    ExitCode::SUCCESS
}
