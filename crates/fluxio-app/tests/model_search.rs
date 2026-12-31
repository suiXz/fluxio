mod common;

use std::collections::HashSet;

use common::{git, make_demo};
use fluxio_app::model::search::{
    Filters, SearchMode, SearchQuery, SearchState, find_ranges, found_first, parse_day,
};
use fluxio_app::model::search_texts::SearchTexts;
use fluxio_app::model::snapshot::RepoSnapshot;
use fluxio_core::{ChangeStatus, CommitId, FileChange};
use fluxio_git::GixRepository;
use fluxio_git::search::Found;

fn demo() -> (tempfile::TempDir, RepoSnapshot) {
    let dir = tempfile::tempdir().unwrap();
    let repo = GixRepository::open(&make_demo(dir.path())).unwrap();
    let snapshot = RepoSnapshot::load(&repo).unwrap();
    (dir, snapshot)
}

fn message(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.to_owned(),
        ..Default::default()
    }
}

fn texts(snapshot: &RepoSnapshot) -> SearchTexts {
    SearchTexts::read(snapshot.all_commits(), None)
}

/// Commits found at once, without reading anything.
fn found(snapshot: &RepoSnapshot, query: &SearchQuery) -> Vec<CommitId> {
    query.plan(snapshot, &texts(snapshot), None).found
}

fn state(snapshot: &RepoSnapshot, query: SearchQuery) -> SearchState {
    let ids = found(snapshot, &query);
    let mut state = SearchState::new(query);
    state.add(ids.into_iter().map(alone), snapshot);
    state
}

fn alone(commit: CommitId) -> Found {
    Found {
        commit,
        files: Vec::new(),
    }
}

#[test]
fn finds_by_summary_author_and_hash() {
    let (_dir, snapshot) = demo();
    assert_eq!(found(&snapshot, &message("report")).len(), 5);
    assert_eq!(found(&snapshot, &message(" BRUNO ")).len(), 8);
    let fix = snapshot
        .commits
        .iter()
        .find(|c| c.summary == "Fix date format");
    let id = &fix.unwrap().id;
    let by_hash = found(&snapshot, &message(&id.as_str()[..7]));
    assert_eq!(by_hash.iter().collect::<Vec<_>>(), [id]);
}

#[test]
fn an_empty_query_finds_nothing() {
    let (_dir, snapshot) = demo();
    for mode in [SearchMode::Message, SearchMode::Content, SearchMode::File] {
        let query = SearchQuery {
            mode,
            text: "  ".to_owned(),
            ..Default::default()
        };
        assert!(query.is_empty());
        assert_eq!(
            query.plan(&snapshot, &texts(&snapshot), None),
            Default::default()
        );
    }
    assert!(!state(&snapshot, message("")).is_active());
}

#[test]
fn the_other_messages_are_left_to_read() {
    let (_dir, snapshot) = demo();
    let plan = message("report").plan(&snapshot, &texts(&snapshot), None);
    assert_eq!(plan.message.as_deref(), Some("report"));
    assert_eq!(
        plan.found.len() + plan.to_read.len(),
        snapshot.commits.len()
    );
    assert!(plan.changes.is_none());
    // Commits searched before are left out.
    let plan = message("report").plan(&snapshot, &texts(&snapshot), Some(&snapshot));
    assert!(plan.found.is_empty() && plan.to_read.is_empty());
}

#[test]
fn navigation_wraps_around() {
    let (_dir, snapshot) = demo();
    let mut search = state(&snapshot, message("topic"));
    assert_eq!(search.matches.len(), 4);
    assert_eq!(search.current, Some(0));
    search.previous();
    assert_eq!(search.current, Some(3));
    search.next();
    assert_eq!(search.current, Some(0));
    assert_eq!(search.current_row(), Some(search.matches[0]));
}

#[test]
fn filters_add_up_and_are_enough_alone() {
    let (_dir, snapshot) = demo();
    let bruno = Filters {
        author: Some("Bruno".to_owned()),
        ..Default::default()
    };
    let name = texts(&snapshot)
        .authors()
        .into_iter()
        .find(|a| a.starts_with("Bruno"));
    let mut query = SearchQuery {
        filters: Filters {
            author: name,
            ..bruno
        },
        ..Default::default()
    };
    assert_eq!(query.filter_count(), 1);
    let all = found(&snapshot, &query);
    assert_eq!(all.len(), 8);
    query.filters.current_branch = true;
    assert_eq!(query.filter_count(), 2);
    let here = found(&snapshot, &query);
    assert!(here.len() < all.len() && !here.is_empty());
    assert!(here.iter().all(|id| snapshot.is_in_head(id)));
    query.filters.until = Some((1999, 12, 31));
    assert!(found(&snapshot, &query).is_empty());
    query.filters.until = Some((9999, 1, 1));
    query.filters.since = Some((1999, 12, 31));
    assert_eq!(found(&snapshot, &query), here);
}

#[test]
fn a_path_or_a_content_is_read_by_git() {
    let (_dir, snapshot) = demo();
    let content = SearchQuery {
        mode: SearchMode::Content,
        text: " a b ".to_owned(),
        ignore_case: true,
        ..Default::default()
    };
    assert!(content.reads_changes() && content.reads_files());
    let changes = content
        .plan(&snapshot, &texts(&snapshot), None)
        .changes
        .unwrap();
    // The spaces are part of the text.
    assert_eq!(changes.text.as_deref(), Some(" a b "));
    assert!(changes.ignore_case && changes.path.is_none());

    let mut file = message("src/");
    file.mode = SearchMode::File;
    file.filters.path = "ignored".to_owned();
    assert_eq!(file.filter_count(), 0);
    assert!(file.reads_changes() && !file.reads_files());
    let changes = file
        .plan(&snapshot, &texts(&snapshot), None)
        .changes
        .unwrap();
    assert_eq!(
        (changes.text, changes.path.as_deref()),
        (None, Some("src/"))
    );

    // Both: the commits whose title has the text are known, their files are not.
    let mut both = message("report");
    both.filters.path = "src/".to_owned();
    let plan = both.plan(&snapshot, &texts(&snapshot), None);
    assert!(plan.found.is_empty());
    assert_eq!(plan.written.len(), 5);
    assert_eq!(plan.to_read.len(), snapshot.commits.len());
    file.text = "//".to_owned();
    assert!(file.is_empty());
}

#[test]
fn results_keep_their_commit_when_the_graph_changes() {
    let (_dir, snapshot) = demo();
    let mut search = state(&snapshot, message("report"));
    search.next();
    let current = snapshot.commits[search.current_row().unwrap()].id.clone();
    let others: HashSet<String> = snapshot.all_ref_names_except("main");
    let filtered = snapshot.filtered(&others);
    search.place_again(&filtered, Some(&current));
    assert!(search.hidden > 0);
    assert_eq!(search.total(), 5);
    let back = filtered.filtered(&HashSet::new());
    search.place_again(&back, Some(&current));
    assert_eq!((search.hidden, search.matches.len()), (0, 5));
    assert_eq!(back.commits[search.current_row().unwrap()].id, current);
}

#[test]
fn results_come_in_any_order_and_keep_the_current_one() {
    let (_dir, snapshot) = demo();
    let mut search = SearchState::new(message("x"));
    let id = |row: usize| snapshot.commits[row].id.clone();
    let files = Found {
        commit: id(5),
        files: vec!["a".to_owned()],
    };
    assert!(search.add([files], &snapshot));
    assert!(!search.add([alone(id(2)), alone(id(8))], &snapshot));
    assert_eq!(search.matches, [2, 5, 8]);
    assert_eq!(search.current_row(), Some(5));
    assert!(search.is_match(8) && !search.is_match(3));
    assert_eq!(search.files_of(&id(5)), ["a"]);
    assert!(search.files_of(&id(3)).is_empty());
}

#[test]
fn the_files_found_come_first() {
    let change = |path: &str, old: Option<&str>| FileChange {
        path: path.to_owned(),
        old_path: old.map(str::to_owned),
        status: ChangeStatus::Modified,
        additions: 0,
        deletions: 0,
        is_binary: false,
        lfs: None,
        is_missing: false,
    };
    let changes = [
        change("a", None),
        change("b", None),
        change("new", Some("old")),
    ];
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(found_first(&changes, &names(&["old"])), [2, 0, 1]);
    assert_eq!(found_first(&changes, &names(&["b"])), [1, 0, 2]);
    assert_eq!(found_first(&changes, &[]), [0, 1, 2]);
}

#[test]
fn authors_are_the_most_active_first() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    for name in ["Zoe", "Ada", "Zoe", "Bob"] {
        let author = format!("{name} <a@example.test>");
        let args = [
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
            "--author",
            &author,
        ];
        git(dir.path(), &args);
    }
    let snapshot = RepoSnapshot::load(&GixRepository::open(dir.path()).unwrap()).unwrap();
    assert_eq!(texts(&snapshot).authors(), ["Zoe", "Ada", "Bob"]);
}

#[test]
fn days_are_read_as_they_are_written() {
    let start = |text| parse_day(text, true, false);
    let end = |text| parse_day(text, true, true);
    assert_eq!(start("2026-12-24"), Some((2026, 12, 24)));
    assert_eq!(start(" 24/12/2026 "), Some((2026, 12, 24)));
    assert_eq!(
        (start("2026"), end("2026")),
        (Some((2026, 1, 1)), Some((2026, 12, 31)))
    );
    assert_eq!(
        (start("2024-02"), end("2024-02")),
        (Some((2024, 2, 1)), Some((2024, 2, 29)))
    );
    assert_eq!(end("02/2023"), Some((2023, 2, 28)));
    assert_eq!(end("2026-04"), Some((2026, 4, 30)));
    for wrong in [
        "",
        "x",
        "2026-13",
        "2026-02-30",
        "20",
        "2026-1-2-3",
        "-",
        "2026-",
        "+2026",
    ] {
        assert_eq!(start(wrong), None, "{wrong}");
    }
    // Which of the two is the month would be a guess.
    assert_eq!(parse_day("12/11/2026", false, false), None);
}

#[test]
fn the_text_is_found_in_a_line_whatever_its_case() {
    assert_eq!(find_ranges("ab AB ab", "ab", false), [0..2, 6..8]);
    assert_eq!(find_ranges("ab AB ab", "aB", true), [0..2, 3..5, 6..8]);
    assert_eq!(find_ranges("é É", "É", true), [0..2, 3..5]);
    // This letter becomes two in lower case.
    assert_eq!(find_ranges("aİbİ", "i", true), [1..3, 4..6]);
    assert_eq!(find_ranges("xİyİ", "İ", true), [1..3, 4..6]);
    assert_eq!(
        find_ranges("aaa", "aa", true),
        std::iter::once(0..2).collect::<Vec<_>>()
    );
    assert!(find_ranges("abc", "", true).is_empty());
}

#[test]
fn texts_are_completed_with_the_new_commits_only() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let open = || RepoSnapshot::load(&GixRepository::open(&demo).unwrap()).unwrap();
    let old = open();
    let known = texts(&old);
    let author = "--author=Zoé <zoe@example.test>";
    git(
        &demo,
        &["commit", "-q", "--allow-empty", "-m", "Nouveauté", author],
    );
    let new = open();
    assert!(known.is_of(old.all_commits()) && !known.is_of(new.all_commits()));
    let completed = SearchTexts::read(new.all_commits(), Some(&known));
    let whole = texts(&new);
    for (row, commit) in new.commits.iter().enumerate() {
        assert_eq!(completed.title(row), commit.summary);
        let author = (&*commit.author.name, &*commit.author.email);
        assert_eq!(completed.author(row), author);
        assert_eq!(whole.author(row), author);
        assert_eq!(
            completed.is_since(row, (2020, 1, 1)),
            whole.is_since(row, (2020, 1, 1))
        );
    }
    assert_eq!(completed.authors(), whole.authors());
    let plan = message("zoé").plan(&new, &completed, Some(&old));
    assert_eq!(plan.found.len(), 1);
    // Commits already searched are left out.
    let plan = message("report").plan(&new, &completed, Some(&old));
    assert!(plan.found.is_empty());
}
