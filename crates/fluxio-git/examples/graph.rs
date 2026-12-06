//! Prints the commit graph of a repository as text, with load timings on stderr.
//!
//! Usage: graph <repo> [--limit N]

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use fluxio_core::{CommitId, GraphBuilder, RepositoryReader, order_commits, render_ascii};
use fluxio_git::GixRepository;

const FIRST_ROWS: usize = 50;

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
    let (head, refs, commits) = match (repo.head(), repo.refs(), repo.commits()) {
        (Ok(head), Ok(refs), Ok(commits)) => (head, refs, commits),
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let read = start.elapsed();

    let ordered = order_commits(commits);
    let order = start.elapsed();

    let mut builder = GraphBuilder::new(head.target());
    let mut rows = Vec::with_capacity(ordered.len());
    let mut first_rows = None;
    for commit in &ordered {
        rows.push(builder.push(&commit.id, &commit.parents));
        if rows.len() == FIRST_ROWS {
            first_rows = Some(start.elapsed());
        }
    }
    let total = start.elapsed();
    let first_rows = first_rows.unwrap_or(total);

    let mut decorations: HashMap<&CommitId, Vec<&str>> = HashMap::new();
    for git_ref in &refs {
        decorations
            .entry(&git_ref.target)
            .or_default()
            .push(&git_ref.name);
    }
    let shown = limit.min(ordered.len());
    let labels: Vec<String> = ordered[..shown]
        .iter()
        .map(|c| match decorations.get(&c.id) {
            Some(names) => format!("{} {} ({})", c.id.short(), c.summary, names.join(", ")),
            None => format!("{} {}", c.id.short(), c.summary),
        })
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    print!("{}", render_ascii(&rows[..shown], &labels));

    let lanes_max = rows.iter().map(|r| r.width()).max().unwrap_or(0);
    eprintln!(
        "commits={} lanes_max={} read={}ms order={}ms first_rows={}ms total={}ms",
        ordered.len(),
        lanes_max,
        read.as_millis(),
        (order - read).as_millis(),
        first_rows.as_millis(),
        total.as_millis(),
    );
    ExitCode::SUCCESS
}
