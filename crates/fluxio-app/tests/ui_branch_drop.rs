mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, resize, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext, point, px,
};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn commit(repo: &Path, file: &str, text: &str) {
    std::fs::write(repo.join(file), format!("{text}\n")).unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", text]);
}

/// `main`, one commit ahead of its remote branch; `clash`, which changed the same file; `topic`,
/// already sent, which did not; and `ahead`, one commit after `main`.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (repo, origin) = (dir.path().join("repo"), dir.path().join("origin.git"));
    std::fs::create_dir(&repo).unwrap();
    git(dir.path(), &["init", "-q", "--bare", "origin.git"]);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    git(&repo, &["config", "merge.ff", "true"]);
    git(
        &repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    commit(&repo, "a.txt", "one");
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["switch", "-q", "-c", "clash"]);
    commit(&repo, "a.txt", "theirs");
    git(&repo, &["switch", "-q", "-c", "topic", "main"]);
    commit(&repo, "b.txt", "apart");
    git(&repo, &["push", "-q", "-u", "origin", "topic"]);
    git(&repo, &["switch", "-q", "main"]);
    commit(&repo, "a.txt", "ours");
    git(&repo, &["switch", "-q", "-c", "ahead"]);
    commit(&repo, "c.txt", "next");
    git(&repo, &["switch", "-q", "main"]);
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    cx.update(fluxio_app::git_choice::search_again);
    resize(cx, handle, 1400., 900.);
    cx.run_until_parked();
    let f = Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    };
    f.click(cx, "folder:Remote:origin");
    f
}

impl Fixture {
    fn window<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> R,
    ) -> R {
        let done = cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        done.unwrap()
    }

    fn drop(&self, cx: &mut TestAppContext, from: &str, onto: &str) {
        let id = |name: &str| ElementId::Name(format!("ref:{name}").into());
        let (from, onto) = (id(from), id(onto));
        self.window(cx, |window, cx| window.drag_to(from, onto, cx));
    }

    fn has(&self, cx: &mut TestAppContext, label: &str) -> bool {
        self.window(cx, |window, _| window.try_find_by_label(label).is_some())
    }

    #[track_caller]
    fn choose(&self, cx: &mut TestAppContext, label: &str) {
        assert!(self.has(cx, label), "no entry {label}");
        self.window(cx, |window, cx| {
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        });
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.view.read(cx).has_drop_menu())
    }

    fn sha(&self, name: &str) -> String {
        git(&self.repo, &["rev-parse", name])
    }

    fn current(&self) -> String {
        git(&self.repo, &["branch", "--show-current"])
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        self.window(cx, |window, cx| window.click(id, cx));
    }

    fn sees(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        self.window(cx, |window, _| window.try_find(id).is_some())
    }
}

#[gpui_kit::test]
fn dropping_a_branch_only_opens_a_menu_that_foresees_a_conflict(cx: &mut TestAppContext) {
    let f = open(cx);
    let before = f.sha("main");
    f.drop(cx, "clash", "main");
    assert!(f.is_open(cx));
    assert!(f.has(cx, "Merge clash into main… — Expect a conflict in a.txt."));
    assert!(f.has(
        cx,
        "Rebase clash onto main… — Checks out clash first. 1 commit goes after those of main. Will stop at commit 1 of 1: conflict in a.txt."
    ));
    assert_eq!(f.sha("main"), before);
    f.choose(cx, "Cancel");
    assert!(!f.is_open(cx));
}

#[gpui_kit::test]
fn a_branch_is_merged_into_the_one_it_is_dropped_on(cx: &mut TestAppContext) {
    let f = open(cx);
    f.drop(cx, "ahead", "main");
    f.choose(cx, "Merge ahead into main… — Can fast-forward.");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.sha("main"), f.sha("ahead"));
}

#[gpui_kit::test]
fn a_merge_into_another_branch_checks_it_out_first(cx: &mut TestAppContext) {
    let f = open(cx);
    f.drop(cx, "main", "topic");
    f.choose(
        cx,
        "Merge main into topic… — Checks out topic first. Applies without a conflict.",
    );
    assert_eq!(f.current(), "topic");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.sha("topic^2"), f.sha("main"));
}

#[gpui_kit::test]
fn nothing_starts_when_the_checkout_is_refused(cx: &mut TestAppContext) {
    let f = open(cx);
    let before = f.sha("clash");
    std::fs::write(f.repo.join("a.txt"), "typed\n").unwrap();
    f.drop(cx, "topic", "clash");
    f.choose(
        cx,
        "Merge topic into clash… — Checks out clash first. Applies without a conflict.",
    );
    assert_eq!(f.current(), "main");
    assert_eq!(f.sha("clash"), before);
    // A checkout made later does not start it either.
    git(&f.repo, &["checkout", "-q", "--", "a.txt"]);
    git(&f.repo, &["switch", "-q", "clash"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert!(!f.sees(cx, "prompt-confirm"));
}

#[gpui_kit::test]
fn a_branch_dropped_on_its_remote_one_is_pushed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.drop(cx, "main", "origin/main");
    assert!(f.has(
        cx,
        "Rebase main onto origin/main… — main already has every commit of origin/main."
    ));
    f.choose(cx, "Push main to origin/main — 1 commit to send.");
    assert_eq!(f.sha("origin/main"), f.sha("main"));
    f.drop(cx, "main", "origin/main");
    assert!(f.has(cx, "Push main to origin/main — It is already there."));
}

#[gpui_kit::test]
fn a_push_under_another_name_or_over_commits_is_asked_first(cx: &mut TestAppContext) {
    let f = open(cx);
    let before = f.sha("origin/main");
    f.drop(cx, "ahead", "origin/main");
    f.choose(cx, "Push ahead to origin/main… — 2 commits to send.");
    assert!(f.sees(cx, "push-name"));
    assert_eq!(f.sha("origin/main"), before);
    f.window(cx, |window, cx| window.press("escape", cx));
    f.drop(cx, "main", "origin/topic");
    f.choose(
        cx,
        "Push main to origin/topic… — Refused without force: origin/topic has other commits.",
    );
    assert!(f.sees(cx, "prompt-confirm"));
    assert!(f.has(cx, "Force push main to origin/topic?"));
}

#[gpui_kit::test]
fn a_rebase_says_when_it_will_take_a_force_push(cx: &mut TestAppContext) {
    let f = open(cx);
    f.drop(cx, "topic", "main");
    assert!(f.has(
        cx,
        "Rebase topic onto main… — Checks out topic first. 1 commit is already on origin/topic: it will take a force push. Applies without a conflict."
    ));
}

#[gpui_kit::test]
fn two_branches_of_the_server_have_nothing_to_do_together(cx: &mut TestAppContext) {
    let f = open(cx);
    f.drop(cx, "origin/topic", "origin/main");
    assert!(f.has(
        cx,
        "Nothing to do here — These two branches are on the server."
    ));
    f.window(cx, |window, cx| window.press("escape", cx));
    assert!(!f.is_open(cx));
}

#[gpui_kit::test]
fn the_labels_of_the_graph_are_dragged_too(cx: &mut TestAppContext) {
    let f = open(cx);
    let row = cx.update(|cx| {
        let snapshot = f.view.read(cx).snapshot().unwrap();
        snapshot
            .commits
            .iter()
            .position(|c| c.summary == "theirs")
            .unwrap()
    });
    f.window(cx, |window, cx| {
        window.drag_to(("ref-label", row), "ref:main", cx)
    });
    assert!(f.has(cx, "Merge clash into main… — Expect a conflict in a.txt."));
}

#[gpui_kit::test]
fn the_label_of_the_branch_follows_the_pointer(cx: &mut TestAppContext) {
    let f = open(cx);
    let from = f.window(cx, |window, _| {
        window
            .find(ElementId::Name("ref:clash".into()))
            .bounds()
            .center()
    });
    let away = from + point(px(120.), px(60.));
    f.window(cx, |window, cx| {
        window.pointer_move(from, None, cx);
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(away, Some(MouseButton::Left), cx);
    });
    let label = f.window(cx, |window, _| window.find("dragged-branch").bounds());
    assert!(label.left() - away.x < px(20.) && label.top() - away.y < px(20.));
    f.window(cx, |window, cx| {
        window.pointer_up(away, MouseButton::Left, cx)
    });
    let gone = f.window(cx, |window, _| window.try_find("dragged-branch").is_none());
    assert!(gone, "the label goes away with the drag");
}
