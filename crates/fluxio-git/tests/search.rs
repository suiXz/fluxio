mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use common::git;
use fluxio_core::{CommitId, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::on_demand::is_partial_clone;
use fluxio_git::programs::TerminalEnv;
use fluxio_git::search::{Found, HistorySearch, SearchNews};

fn commit(root: &Path, file: &str, text: &str, message: &str) -> CommitId {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
    CommitId::new(git(root, &["rev-parse", "HEAD"]))
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    /// Newest first.
    commits: Vec<CommitId>,
}

/// Five commits: a text comes, moves, changes its case, goes away; the last one is elsewhere.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    git(&root, &["init", "-q", "-b", "main"]);
    let mut commits = vec![
        commit(&root, "src/login/form.rs", "checkToken\nend\n", "Add"),
        commit(&root, "src/login/form.rs", "end\ncheckToken\n", "Move"),
        commit(&root, "src/login/form.rs", "end\nchecktoken\n", "Case"),
        commit(&root, "src/login/form.rs", "end\n", "Remove"),
        commit(&root, "docs/a [b].md", "words\n", "Docs"),
    ];
    commits.reverse();
    Fixture {
        _dir: dir,
        root,
        commits,
    }
}

impl Fixture {
    fn search(&self, search: &HistorySearch) -> Vec<Found> {
        let mut found = Vec::new();
        let mut searched = 0;
        search
            .run(
                Path::new("git"),
                &TerminalEnv::default(),
                &self.root,
                &self.commits,
                &AtomicBool::new(false),
                |news| match news {
                    SearchNews::Found(more) => found.extend(more),
                    SearchNews::Searched(count) => searched = count,
                },
            )
            .unwrap();
        assert_eq!(searched, self.commits.len());
        found
    }

    fn summaries(&self, search: &HistorySearch) -> Vec<String> {
        let found = self.search(search);
        let name = |f: &Found| git(&self.root, &["log", "-1", "--format=%s", f.commit.as_str()]);
        found.iter().map(name).collect()
    }
}

fn text(text: &str, ignore_case: bool) -> HistorySearch {
    HistorySearch {
        text: Some(text.to_owned()),
        ignore_case,
        path: None,
    }
}

fn path(path: &str) -> HistorySearch {
    HistorySearch {
        path: Some(path.to_owned()),
        ..Default::default()
    }
}

#[test]
fn finds_the_commits_that_add_or_remove_a_text() {
    let fixture = fixture();
    // The line that only moved is not found; the first commit of the repository is.
    assert_eq!(
        fixture.summaries(&text("checkToken", false)),
        ["Case", "Add"]
    );
    let found = fixture.search(&text("checkToken", false));
    assert_eq!(found[0].files, ["src/login/form.rs"]);
}

#[test]
fn case_can_be_ignored() {
    let fixture = fixture();
    assert_eq!(
        fixture.summaries(&text("CHECKTOKEN", true)),
        ["Remove", "Add"]
    );
    assert!(fixture.search(&text("CHECKTOKEN", false)).is_empty());
}

#[test]
fn a_text_that_looks_like_an_option_is_only_a_text() {
    let fixture = fixture();
    assert!(fixture.search(&text("--help", false)).is_empty());
    assert!(fixture.search(&text("-- \n\"$(id)", false)).is_empty());
}

#[test]
fn a_name_is_found_in_every_folder() {
    let fixture = fixture();
    let all = ["Remove", "Case", "Move", "Add"];
    let native = ["src", "login", "form.rs"].join(std::path::MAIN_SEPARATOR_STR);
    for name in [
        native.as_str(),
        "form.rs",
        "FORM.RS",
        "login",
        "src/login/",
        "/src/login",
        "*.rs",
        "login/form.rs",
        // A part of a name is enough.
        "form",
        "ORM.r",
        "log",
        "src/log",
        "gin/fo",
    ] {
        assert_eq!(fixture.summaries(&path(name)), all, "{name}");
    }
    // Only a folder ends with a slash, and its name is whole.
    assert!(fixture.search(&path("form.rs/")).is_empty());
    assert!(fixture.search(&path("log/")).is_empty());
    // With a star, the name is taken as it is written.
    assert!(fixture.search(&path("for*")).len() == all.len());
    assert!(fixture.search(&path("*orm")).is_empty());
}

#[test]
fn brackets_and_spaces_of_a_name_are_kept_as_they_are() {
    let fixture = fixture();
    let found = fixture.search(&path("a [b].md"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].files, ["docs/a [b].md"]);
}

#[test]
fn a_text_can_be_searched_in_one_folder_only() {
    let fixture = fixture();
    let search = |path: &str| HistorySearch {
        path: Some(path.to_owned()),
        ..text("checkToken", false)
    };
    assert_eq!(fixture.summaries(&search("src/")), ["Case", "Add"]);
    assert!(fixture.search(&search("docs/")).is_empty());
}

#[test]
fn only_the_given_commits_are_searched() {
    let mut fixture = fixture();
    fixture.commits.truncate(3);
    assert_eq!(fixture.summaries(&text("checkToken", false)), ["Case"]);
    fixture.commits.clear();
    assert!(fixture.search(&text("checkToken", false)).is_empty());
}

#[test]
fn a_stopped_search_ends_early_and_keeps_what_it_found() {
    let fixture = fixture();
    let stop = AtomicBool::new(false);
    // Far more than a pipe holds.
    let many: Vec<_> = fixture
        .commits
        .iter()
        .cycle()
        .take(200_000)
        .cloned()
        .collect();
    let mut searched = 0;
    let mut found = 0;
    let result = path("form.rs").run(
        Path::new("git"),
        &TerminalEnv::default(),
        &fixture.root,
        &many,
        &stop,
        |news| match news {
            SearchNews::Found(more) => {
                found += more.len();
                stop.store(true, Ordering::Relaxed);
            }
            SearchNews::Searched(count) => searched = count,
        },
    );
    assert!(result.is_err_and(|err| err == Default::default()));
    assert!(found > 0 && searched < many.len(), "{found} {searched}");
}

#[test]
fn a_git_that_cannot_run_or_fails_says_so() {
    let fixture = fixture();
    let run = |program: &str, folder: &Path| {
        let env = TerminalEnv::default();
        let stop = AtomicBool::new(false);
        let program = Path::new(program);
        text("a", false).run(program, &env, folder, &fixture.commits, &stop, |_| ())
    };
    assert!(run("/nowhere/git", &fixture.root).is_err());
    let elsewhere = tempfile::tempdir().unwrap();
    let failure = run("git", elsewhere.path()).unwrap_err();
    assert!(!failure.message.is_empty());
}

#[test]
fn a_commit_that_is_gone_does_not_hide_the_next_one() {
    let mut fixture = fixture();
    fixture.commits.insert(1, CommitId::new("1".repeat(40)));
    fixture.commits.insert(3, CommitId::new("2".repeat(40)));
    let found = fixture.summaries(&path("form.rs"));
    assert_eq!(found, ["Remove", "Case", "Move", "Add"]);
}

#[test]
fn finds_a_word_of_the_description() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    let with = commit(root, "a", "1", "Title\n\nAvoids a Data Loss.");
    let without = commit(root, "a", "2", "Data loss in the title only");
    let repo = GixRepository::open(root).unwrap();
    let ids = [without.clone(), with.clone()];
    let stop = AtomicBool::new(false);
    let found = repo.find_in_messages(&ids, "data loss", &stop).unwrap();
    assert_eq!(found, [without, with]);
    assert!(
        repo.find_in_messages(&ids, "nothing", &stop)
            .unwrap()
            .is_empty()
    );
    stop.store(true, Ordering::Relaxed);
    assert!(
        repo.find_in_messages(&ids, "data", &stop)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_partial_clone_is_recognised() {
    let fixture = fixture();
    let repo = |root: &Path| GixRepository::open(root).unwrap().common_dir();
    assert!(!is_partial_clone(&repo(&fixture.root)));
    let target = fixture.root.join("partial");
    git(&fixture.root, &["config", "uploadpack.allowFilter", "true"]);
    let from = fluxio_testkit::file_url(&fixture.root);
    let target_text = target.display().to_string();
    git(
        &fixture.root,
        &["clone", "-q", "--filter=blob:none", &from, &target_text],
    );
    assert!(is_partial_clone(&repo(&target)));
}
