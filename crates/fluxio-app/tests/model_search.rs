mod common;

use common::make_demo;
use fluxio_app::model::palette::lane_color;
use fluxio_app::model::search::{SearchState, find_matches};
use fluxio_core::{Commit, RepositoryReader, order_commits};
use fluxio_git::GixRepository;

fn demo_commits() -> (tempfile::TempDir, Vec<Commit>) {
    let dir = tempfile::tempdir().unwrap();
    let repo = GixRepository::open(&make_demo(dir.path())).unwrap();
    let commits = order_commits(repo.commits().unwrap());
    (dir, commits)
}

#[test]
fn finds_by_summary() {
    let (_dir, commits) = demo_commits();
    assert_eq!(find_matches(&commits, "report").len(), 5);
}

#[test]
fn finds_by_author_name() {
    let (_dir, commits) = demo_commits();
    assert_eq!(find_matches(&commits, "bruno").len(), 8);
}

#[test]
fn finds_by_hash_prefix() {
    let (_dir, commits) = demo_commits();
    let row = commits
        .iter()
        .position(|c| c.summary == "Fix date format")
        .unwrap();
    assert_eq!(
        find_matches(&commits, &commits[row].id.as_str()[..7]),
        vec![row]
    );
}

#[test]
fn empty_query_finds_nothing() {
    let (_dir, commits) = demo_commits();
    assert!(find_matches(&commits, "  ").is_empty());
}

#[test]
fn navigation_wraps_around() {
    let (_dir, commits) = demo_commits();
    let mut search = SearchState::new(&commits, "topic");
    assert_eq!(search.matches.len(), 4);
    assert_eq!(search.current, Some(0));
    search.previous();
    assert_eq!(search.current, Some(3));
    search.next();
    assert_eq!(search.current, Some(0));
    assert_eq!(search.current_row(), Some(search.matches[0]));
}

#[test]
fn lane_colors_cycle() {
    assert_eq!(lane_color(0, true), 0x5AA9E6);
    assert_eq!(lane_color(12, true), 0x7BC47F);
}
