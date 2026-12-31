//! A long history: its most recent commits are shown while the others are being read.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use common::{git, open_repo};
use fluxio_app::model::snapshot::RepoSnapshot;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::GitRef;
use fluxio_git::{FirstPart, GixRepository};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Context, Entity, TestAppContext, Window};

/// 600 commits on `main`, with `old` far down and `side`, two commits ahead of `near`, at the top.
/// The first commit is put away: the reading fails there, once the most recent ones are shown.
struct Long {
    dir: tempfile::TempDir,
    first: (PathBuf, PathBuf),
}

impl Long {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        // Each commit in a file of its own.
        git(&repo, &["config", "fastimport.unpackLimit", "5000"]);
        let mut import = String::new();
        let mut commit = |branch: &str, from: &str, i: usize| {
            let time = 1_700_000_000 + i;
            import += &format!(
                "commit refs/heads/{branch}\nmark :{i}\n\
                 committer T <t@example.test> {time} +0000\ndata 3\n{i:03}\n{from}"
            );
        };
        for i in 1..=600 {
            commit("main", "", i);
        }
        commit("side", "from :590\n", 601);
        commit("side", "", 602);
        import += "reset refs/heads/near\nfrom :590\n\nreset refs/heads/old\nfrom :10\n\n";
        let mut run = Command::new("git")
            .args(["fast-import", "--quiet"])
            .current_dir(&repo)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut run.stdin.take().unwrap(), import.as_bytes()).unwrap();
        assert!(run.wait().unwrap().success());
        git(&repo, &["reset", "-q", "--hard"]);
        let id = git(&repo, &["rev-list", "--max-parents=0", "main"]);
        let object = repo.join(".git/objects").join(&id[..2]).join(&id[2..]);
        let away = dir.path().join("away");
        std::fs::rename(&object, &away).unwrap();
        Self {
            dir,
            first: (object, away),
        }
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn open(&self, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<RepoView>) {
        let part = FirstPart {
            commits: 500,
            after: Duration::ZERO,
        };
        let reader = GixRepository::open(&self.repo()).unwrap();
        let reader = Arc::new(reader.with_first_part(part));
        let settings = self.dir.path().join("settings");
        let (handle, view) = open_repo(cx, reader, &self.repo(), &settings);
        assert_eq!(
            read(cx, &view, |s| (s.is_partial(), s.commits.len())),
            (true, 256)
        );
        (handle, view)
    }

    /// Reads the rest.
    fn come(&self, cx: &mut TestAppContext, view: &Entity<RepoView>) {
        std::fs::rename(&self.first.1, &self.first.0).unwrap();
        cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        assert_eq!(
            read(cx, view, |s| (s.is_partial(), s.commits.len())),
            (false, 602)
        );
    }
}

fn read<T>(
    cx: &mut TestAppContext,
    view: &Entity<RepoView>,
    what: impl FnOnce(&RepoSnapshot) -> T,
) -> T {
    cx.update(|cx| what(view.read(cx).snapshot().unwrap()))
}

fn act(
    cx: &mut TestAppContext,
    (handle, view): &(AnyWindowHandle, Entity<RepoView>),
    what: impl FnOnce(&mut RepoView, &mut Window, &mut Context<RepoView>),
) {
    cx.update_window(*handle, |_, window, cx| {
        view.update(cx, |view, cx| what(view, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

fn selected(cx: &mut TestAppContext, view: &Entity<RepoView>) -> String {
    let row = cx.update(|cx| view.read(cx).selected_row().unwrap());
    read(cx, view, |s| s.commits[row].summary.clone())
}

fn branch(cx: &mut TestAppContext, view: &Entity<RepoView>, name: &str) -> GitRef {
    let found = |s: &RepoSnapshot| s.refs.iter().find(|r| r.name == name).cloned();
    read(cx, view, found).unwrap()
}

fn sees(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_commit_chosen_and_the_scroll_stay_when_the_rest_comes(cx: &mut TestAppContext) {
    let long = Long::new();
    let opened = long.open(cx);
    let view = &opened.1;
    assert_eq!(selected(cx, view), "600");
    act(cx, &opened, |view, _, cx| view.select_row(200, cx));
    let before = (selected(cx, view), read(cx, view, |s| s.commits.id(255)));
    long.come(cx, view);
    let after = (selected(cx, view), read(cx, view, |s| s.commits.id(255)));
    assert_eq!(before, after);
}

#[gpui_kit::test]
fn a_line_says_that_the_rest_is_being_read(cx: &mut TestAppContext) {
    let long = Long::new();
    let opened = long.open(cx);
    act(cx, &opened, |view, _, cx| view.select_row(255, cx));
    assert!(sees(cx, opened.0, "reading-history"));
    long.come(cx, &opened.1);
    assert!(!sees(cx, opened.0, "reading-history"));
}

#[gpui_kit::test]
fn an_old_branch_is_shown_once_its_commit_is_there(cx: &mut TestAppContext) {
    let long = Long::new();
    let opened = long.open(cx);
    let old = branch(cx, &opened.1, "old");
    act(cx, &opened, |view, window, cx| {
        view.reveal_ref(&old, window, cx)
    });
    assert_eq!(selected(cx, &opened.1), "600");
    long.come(cx, &opened.1);
    assert_eq!(selected(cx, &opened.1), "010");
}

#[gpui_kit::test]
fn choosing_a_commit_meanwhile_gives_up_the_old_branch(cx: &mut TestAppContext) {
    let long = Long::new();
    let opened = long.open(cx);
    let old = branch(cx, &opened.1, "old");
    act(cx, &opened, |view, window, cx| {
        view.reveal_ref(&old, window, cx)
    });
    act(cx, &opened, |view, _, cx| view.select_row(5, cx));
    let chosen = selected(cx, &opened.1);
    long.come(cx, &opened.1);
    assert_eq!(selected(cx, &opened.1), chosen);
}

#[gpui_kit::test]
fn an_old_head_is_selected_once_it_is_there(cx: &mut TestAppContext) {
    let long = Long::new();
    git(&long.repo(), &["symbolic-ref", "HEAD", "refs/heads/old"]);
    let opened = long.open(cx);
    assert_eq!(selected(cx, &opened.1), "602");
    long.come(cx, &opened.1);
    assert_eq!(selected(cx, &opened.1), "010");
}

#[gpui_kit::test]
fn an_old_head_leaves_the_commit_chosen_meanwhile(cx: &mut TestAppContext) {
    let long = Long::new();
    git(&long.repo(), &["symbolic-ref", "HEAD", "refs/heads/old"]);
    let opened = long.open(cx);
    act(cx, &opened, |view, _, cx| view.select_row(7, cx));
    let chosen = selected(cx, &opened.1);
    long.come(cx, &opened.1);
    assert_eq!(selected(cx, &opened.1), chosen);
}

#[gpui_kit::test]
fn nothing_that_counts_commits_starts_before_the_rest(cx: &mut TestAppContext) {
    let long = Long::new();
    let opened = long.open(cx);
    let asks = |cx: &mut TestAppContext| {
        act(cx, &opened, |view, window, cx| {
            view.ask_delete("side", window, cx)
        });
        cx.update(|cx| opened.1.read(cx).prompt().is_some())
    };
    assert!(!asks(cx));
    assert!(sees(cx, opened.0, "notifications"));
    let id = branch(cx, &opened.1, "side").target;
    let reasons = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let entries = opened.1.read(cx).pick_entries(&id);
            let reason = |label: &str| {
                let entry = entries.iter().find(|e| e.label.contains(label)).unwrap();
                entry.reason.clone()
            };
            [reason("Cherry-pick"), reason("Checkout This")]
        })
    };
    let [pick, checkout] = reasons(cx);
    assert!(pick.unwrap().contains("being read"));
    assert_eq!(checkout, None);
    long.come(cx, &opened.1);
    assert!(asks(cx));
    assert_eq!(reasons(cx), [None, None]);
}

fn follow(repo: &Path, branch: &str, target: &str) {
    git(
        repo,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{branch}"),
            target,
        ],
    );
    git(
        repo,
        &["config", &format!("branch.{branch}.remote"), "origin"],
    );
    let merge = format!("refs/heads/{branch}");
    git(repo, &["config", &format!("branch.{branch}.merge"), &merge]);
}

#[gpui_kit::test]
fn branches_are_only_counted_when_the_count_is_right(cx: &mut TestAppContext) {
    let long = Long::new();
    let repo = long.repo();
    git(
        &repo,
        &["remote", "add", "origin", "https://example.test/x.git"],
    );
    follow(&repo, "side", "near");
    follow(&repo, "main", "old");
    let opened = long.open(cx);
    let counts = |cx: &mut TestAppContext, name: &str| {
        read(cx, &opened.1, |s| {
            let state = s.branch_state(name).unwrap();
            (state.on_remote, state.ahead, state.behind)
        })
    };
    assert_eq!(counts(cx, "side"), (true, 2, 0));
    assert_eq!(counts(cx, "main"), (true, 0, 0));
    long.come(cx, &opened.1);
    assert_eq!(counts(cx, "side"), (true, 2, 0));
    assert_eq!(counts(cx, "main"), (true, 590, 0));
}
