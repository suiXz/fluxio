//! Alone in its file: it changes the working directory, which the whole test process shares.

mod common;

use common::make_demo;
use fluxio_git::GixRepository;

#[test]
fn paths_are_absolute_when_opened_with_a_relative_path() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(&demo).unwrap();
    let repo = GixRepository::open(std::path::Path::new("."));
    std::env::set_current_dir(previous).unwrap();
    let repo = repo.unwrap();
    assert!(repo.git_dir().is_absolute(), "{:?}", repo.git_dir());
    assert!(repo.common_dir().is_absolute(), "{:?}", repo.common_dir());
}
