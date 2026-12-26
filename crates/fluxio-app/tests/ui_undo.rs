mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::settings::Draft;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::CommitId;
use fluxio_git::actions::GitAction;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// The demo with an author, after `prepare`, on its uncommitted changes.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    for (key, value) in [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "false"),
    ] {
        git(&demo, &["config", key, value]);
    }
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture.update(cx, |view, cx| view.select_working(cx));
    fixture.reload(cx);
    fixture
}

impl Fixture {
    /// Runs the entry of the commit menu of HEAD, or gives why it is greyed.
    fn pick(&self, cx: &mut TestAppContext, label: &str) -> Option<String> {
        let id = CommitId::new(self.at("HEAD"));
        self.pick_on(cx, id, label)
    }

    fn pick_on(&self, cx: &mut TestAppContext, id: CommitId, label: &str) -> Option<String> {
        let entries = cx.update(|cx| self.view.read(cx).pick_entries(&id));
        let entry = entries.into_iter().find(|entry| entry.label == label);
        let entry = entry.unwrap_or_else(|| panic!("no entry {label}"));
        if entry.reason.is_some() {
            return entry.reason;
        }
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.start_pick(entry.pick, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
        None
    }

    fn update(
        &self,
        cx: &mut TestAppContext,
        update: impl FnOnce(&mut RepoView, &mut gpui_kit::Context<RepoView>),
    ) {
        cx.update(|cx| self.view.update(cx, update));
        cx.run_until_parked();
    }

    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        self.update(cx, |view, cx| view.reload(cx));
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(keys, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_title(&self, cx: &mut TestAppContext, text: &str) {
        self.click(cx, "commit-title");
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn commit(&self, cx: &mut TestAppContext, title: &str) {
        self.type_title(cx, title);
        self.click(cx, "commit-button");
    }

    fn undo(&self, cx: &mut TestAppContext) {
        self.update(cx, |view, cx| view.undo_last(cx));
        self.reload(cx);
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    /// Title of the newest message.
    fn said(&self, cx: &mut TestAppContext) -> Option<String> {
        (0..20usize)
            .rev()
            .find_map(|id| self.label(cx, ("notification-title", id)))
    }

    fn draft(&self, cx: &mut TestAppContext) -> Draft {
        self.label(cx, "toolbar");
        cx.update(|cx| self.view.read(cx).commit_draft(cx))
    }

    fn at(&self, rev: &str) -> String {
        git(&self.demo, &["rev-parse", rev])
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.demo, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }
}

fn staged_change(demo: &Path) {
    git(demo, &["stash", "-q", "--include-untracked"]);
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    git(demo, &["add", "README.md"]);
}

#[gpui_kit::test]
fn a_commit_is_undone_with_its_files_and_its_message(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    let before = fixture.at("HEAD");
    fixture.commit(cx, "Change the README");
    assert_ne!(fixture.at("HEAD"), before);
    assert_eq!(fixture.draft(cx), Draft::default());
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(fixture.draft(cx).title, "Change the README");
    assert_eq!(fixture.said(cx).as_deref(), Some("Commit undone"));
}

#[gpui_kit::test]
fn undoing_a_commit_keeps_what_was_typed_since(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    });
    fixture.commit(cx, "Change the README");
    fixture.type_title(cx, "Next work");
    fixture.undo(cx);
    assert_eq!(fixture.status(), ["M  README.md", "?? new.txt"]);
    assert_eq!(fixture.draft(cx).title, "Next work");
}

#[gpui_kit::test]
fn a_graph_drawn_again_before_the_history_is_read_keeps_the_undo(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    let before = fixture.at("HEAD");
    fixture.type_title(cx, "Change the README");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("commit-button", cx);
    })
    .unwrap();
    // Git has ended, but the commits on screen are still the ones before it.
    while cx.update(|cx| fixture.view.read(cx).is_acting()) {
        assert!(cx.executor().tick());
    }
    assert_ne!(fixture.at("HEAD"), before);
    fixture.update(cx, |view, cx| view.hide_ref("gh-pages", cx));
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.said(cx).as_deref(), Some("Commit undone"));
}

#[gpui_kit::test]
fn an_amend_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        git(demo, &["commit", "-q", "-m", "Mine"]);
        std::fs::write(demo.join("README.md"), "changed again\n").unwrap();
        git(demo, &["add", "README.md"]);
    });
    let before = fixture.at("HEAD");
    fixture.click(cx, "commit-amend");
    fixture.click(cx, "commit-button");
    assert_ne!(fixture.at("HEAD"), before);
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(fixture.said(cx).as_deref(), Some("Amend undone"));
}

#[gpui_kit::test]
fn a_commit_already_pushed_is_not_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    fixture.commit(cx, "Change the README");
    let made = fixture.at("HEAD");
    git(
        &fixture.demo,
        &["update-ref", "refs/remotes/origin/main", &made],
    );
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to undo"));
}

#[gpui_kit::test]
fn a_commit_made_elsewhere_since_is_never_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    fixture.type_title(cx, "Change the README");
    // Made in a terminal, and not seen here yet.
    let elsewhere = ["commit", "-q", "--allow-empty", "--only", "-m", "Else"];
    git(&fixture.demo, &elsewhere);
    fixture.click(cx, "commit-button");
    let made = fixture.at("HEAD");
    assert_eq!(
        git(&fixture.demo, &["log", "-1", "--format=%s", "HEAD~1"]),
        "Else"
    );
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
}

#[gpui_kit::test]
fn the_first_commit_of_a_repository_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["switch", "-q", "--orphan", "fresh"]);
        std::fs::write(demo.join("one.txt"), "one\n").unwrap();
        git(demo, &["add", "one.txt"]);
    });
    fixture.commit(cx, "Start");
    assert_eq!(git(&fixture.demo, &["log", "--format=%s"]), "Start");
    fixture.undo(cx);
    let head = git(&fixture.demo, &["for-each-ref", "refs/heads/fresh"]);
    assert_eq!(head, "");
    assert!(fixture.status().contains(&"A  one.txt".to_owned()));
}

#[gpui_kit::test]
fn only_the_last_action_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        git(demo, &["tag", "v9"]);
    });
    let object = CommitId::new(fixture.at("v9"));
    fixture.update(cx, |view, cx| {
        let name = "v9".to_owned();
        view.run_action(
            fluxio_git::actions::GitAction::DeleteTag { name, object },
            cx,
        )
    });
    fixture.reload(cx);
    fixture.commit(cx, "Change the README");
    fixture.undo(cx);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(git(&fixture.demo, &["tag", "--list", "v9"]), "");
    fixture.undo(cx);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to undo"));
}

const UNCOMMIT: &str = "Undo This Commit";

fn clean(demo: &Path) {
    git(demo, &["stash", "-q", "--include-untracked"]);
    std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    git(demo, &["add", "README.md"]);
    git(demo, &["commit", "-q", "-m", "Mine\n\nBecause.\nReally."]);
}

#[gpui_kit::test]
fn the_last_commit_is_taken_back_and_put_again(cx: &mut TestAppContext) {
    let fixture = open(cx, clean);
    let (made, before) = (fixture.at("HEAD"), fixture.at("HEAD~1"));
    assert_eq!(fixture.pick(cx, UNCOMMIT), None);
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.status(), ["M  README.md"]);
    let draft = fixture.draft(cx);
    assert_eq!(
        (draft.title.as_str(), draft.body.as_str()),
        ("Mine", "Because.\nReally.")
    );
    assert_eq!(
        fixture.said(cx).as_deref(),
        Some("Commit undone, its files are staged")
    );
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), made);
    assert_eq!(fixture.said(cx).as_deref(), Some("Commit put back"));
    assert_eq!(fixture.draft(cx), Draft::default());
}

#[gpui_kit::test]
fn a_message_being_typed_stays_when_a_commit_is_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    });
    fixture.type_title(cx, "Next work");
    fixture.pick(cx, UNCOMMIT);
    assert_eq!(fixture.draft(cx).title, "Next work");
    // An amend shows the message of the commit: what was typed before it comes first.
    git(&fixture.demo, &["commit", "-q", "-m", "Again"]);
    fixture.reload(cx);
    fixture.click(cx, "commit-amend");
    assert_eq!(fixture.draft(cx).title, "Again");
    fixture.pick(cx, UNCOMMIT);
    assert_eq!(fixture.draft(cx).title, "Next work");
    assert_eq!(fixture.status(), ["M  README.md", "?? new.txt"]);
}

#[gpui_kit::test]
fn only_a_plain_commit_at_the_end_of_a_branch_is_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        git(demo, &["switch", "-q", "-c", "side", "HEAD~1"]);
        git(demo, &["commit", "-q", "--allow-empty", "-m", "Side"]);
        git(demo, &["switch", "-q", "main"]);
        git(demo, &["merge", "-q", "--no-edit", "side"]);
    });
    let reason = fixture.pick(cx, UNCOMMIT);
    assert_eq!(reason.as_deref(), Some("it is a merge"));
    let older = CommitId::new(fixture.at("HEAD~1"));
    let entries = cx.update(|cx| fixture.view.read(cx).pick_entries(&older));
    assert!(entries.iter().all(|entry| entry.label != UNCOMMIT));
    git(&fixture.demo, &["switch", "-q", "--detach", "HEAD~1"]);
    fixture.reload(cx);
    let reason = fixture.pick(cx, UNCOMMIT);
    assert_eq!(reason.as_deref(), Some("HEAD is not on a branch"));
}

#[gpui_kit::test]
fn taking_back_a_pushed_commit_is_asked_and_a_revert_offered(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        let made = git(demo, &["rev-parse", "HEAD"]);
        git(demo, &["update-ref", "refs/remotes/origin/main", &made]);
    });
    let (made, before) = (fixture.at("HEAD"), fixture.at("HEAD~1"));
    fixture.pick(cx, UNCOMMIT);
    assert_eq!(fixture.at("main"), made);
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title, Some(format!("Undo {}, already pushed?", &made[..7])));
    fixture.click(cx, "prompt-other");
    assert_eq!(fixture.at("main~1"), made, "a new commit reverts it");
    assert_eq!(fixture.draft(cx), Draft::default());
    git(&fixture.demo, &["reset", "-q", "--hard", &made]);
    fixture.reload(cx);
    fixture.pick(cx, UNCOMMIT);
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.draft(cx).title, "Mine");
}

#[gpui_kit::test]
fn the_first_commit_is_taken_back_and_put_again(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["switch", "-q", "--orphan", "fresh"]);
        std::fs::write(demo.join("one.txt"), "one\n").unwrap();
        git(demo, &["add", "one.txt"]);
        git(demo, &["commit", "-q", "-m", "Start"]);
    });
    let made = fixture.at("HEAD");
    fixture.pick(cx, UNCOMMIT);
    assert_eq!(git(&fixture.demo, &["branch", "--list", "fresh"]), "");
    assert_eq!(fixture.draft(cx).title, "Start");
    fixture.undo(cx);
    assert_eq!(fixture.at("fresh"), made);
}

const RESET: &str = "Put main Back Here…";
const ERASE: &str = "Erase the Uncommitted Changes…";

/// `clean`, with a second commit on a new file.
fn two_commits(demo: &Path) {
    clean(demo);
    std::fs::write(demo.join("two.txt"), "two\n").unwrap();
    git(demo, &["add", "two.txt"]);
    git(demo, &["commit", "-q", "-m", "Two"]);
}

impl Fixture {
    fn ask_reset(&self, cx: &mut TestAppContext, rev: &str) {
        let id = CommitId::new(self.at(rev));
        assert_eq!(self.pick_on(cx, id, RESET), None);
    }

    fn choices(&self, cx: &mut TestAppContext) -> Vec<String> {
        let flags = ["--soft", "--mixed", "--keep", "--hard"];
        flags
            .into_iter()
            .filter_map(|flag| self.label(cx, flag))
            .collect()
    }
}

#[gpui_kit::test]
fn the_branch_is_put_back_from_the_graph_with_the_changes_staged(cx: &mut TestAppContext) {
    let fixture = open(cx, two_commits);
    let (made, target) = (fixture.at("HEAD"), fixture.at("HEAD~2"));
    fixture.ask_reset(cx, "HEAD~2");
    assert_eq!(
        fixture.label(cx, "prompt-title"),
        Some(format!("Put main back on {}?", &target[..7]))
    );
    let list = fixture.label(cx, "prompt-list").unwrap();
    assert!(list.contains("Two\n") && list.ends_with("Mine"), "{list}");
    assert_eq!(
        fixture.choices(cx)[..3],
        [
            "◉ Keep them, staged --soft",
            "○ Keep them, not staged --mixed",
            "○ Take them out of the files --keep",
        ]
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("main"), target);
    assert_eq!(fixture.status(), ["M  README.md", "A  two.txt"]);
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), made);
    assert!(fixture.status().is_empty());
    assert_eq!(fixture.said(cx).as_deref(), Some("Move undone"));
}

#[gpui_kit::test]
fn the_other_ways_to_put_the_branch_back_are_chosen_and_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, two_commits);
    let made = fixture.at("HEAD");
    for (flag, status) in [
        ("--mixed", &[" M README.md", "?? two.txt"][..]),
        ("--keep", &[]),
    ] {
        fixture.ask_reset(cx, "HEAD~2");
        fixture.click(cx, flag);
        fixture.click(cx, "prompt-confirm");
        assert_eq!(fixture.status(), status, "{flag}");
        fixture.undo(cx);
        assert_eq!(fixture.at("main"), made);
        assert!(fixture.status().is_empty(), "{flag}");
    }
}

#[gpui_kit::test]
fn files_staged_after_a_reset_keep_it_from_being_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, two_commits);
    let target = fixture.at("HEAD~1");
    fixture.ask_reset(cx, "HEAD~1");
    fixture.click(cx, "--mixed");
    fixture.click(cx, "prompt-confirm");
    git(&fixture.demo, &["add", "two.txt"]);
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), target);
    assert_eq!(fixture.status(), ["A  two.txt"]);
    assert_eq!(fixture.said(cx).as_deref(), Some("The undo failed"));
}

#[gpui_kit::test]
fn a_commit_off_the_branch_only_replaces_the_files(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        two_commits(demo);
        git(demo, &["switch", "-q", "-c", "side", "HEAD~2"]);
        git(demo, &["commit", "-q", "--allow-empty", "-m", "Side"]);
        git(demo, &["switch", "-q", "main"]);
    });
    fixture.ask_reset(cx, "side");
    let choices = fixture.choices(cx);
    assert_eq!(choices[0], "◉ Take them out of the files --keep");
    assert!(
        !choices
            .iter()
            .any(|c| c.contains("--soft") || c.contains("--mixed"))
    );
    let list = fixture.label(cx, "prompt-list").unwrap();
    assert!(list.starts_with("− ") && list.ends_with("Side"), "{list}");
}

#[gpui_kit::test]
fn commits_already_pushed_ask_for_a_force_push(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        two_commits(demo);
        let pushed = git(demo, &["rev-parse", "HEAD~1"]);
        git(demo, &["update-ref", "refs/remotes/origin/main", &pushed]);
    });
    fixture.ask_reset(cx, "HEAD~2");
    assert_eq!(
        fixture.label(cx, "prompt-warning").as_deref(),
        Some(
            "The remote branch has commits that leave: sending main will take a force push. \
             1 commit leaving the branch was never pushed: only the reflog will keep it."
        )
    );
}

#[gpui_kit::test]
fn putting_a_branch_back_is_greyed_with_its_reason(cx: &mut TestAppContext) {
    let fixture = open(cx, two_commits);
    let reason = fixture.pick(cx, RESET);
    assert_eq!(reason.as_deref(), Some("main is already there"));
    git(&fixture.demo, &["switch", "-q", "--detach"]);
    fixture.reload(cx);
    let older = CommitId::new(fixture.at("HEAD~1"));
    let reason = fixture.pick_on(cx, older, "Put HEAD Back Here…");
    assert_eq!(reason.as_deref(), Some("HEAD is not on a branch"));
}

fn read(fixture: &Fixture, file: &str) -> String {
    std::fs::read_to_string(fixture.demo.join(file)).unwrap()
}

/// `two_commits`, back on the first one, with changes and an ignored file the second one has.
fn before_erasing(demo: &Path) {
    two_commits(demo);
    git(demo, &["branch", "later"]);
    git(demo, &["reset", "-q", "--hard", "HEAD~1"]);
    std::fs::write(demo.join("README.md"), "staged\n").unwrap();
    git(demo, &["add", "README.md"]);
    std::fs::write(demo.join("README.md"), "staged\nnot staged\n").unwrap();
    std::fs::write(demo.join("free.txt"), "free\n").unwrap();
}

#[gpui_kit::test]
fn erasing_everything_shows_the_files_and_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, before_erasing);
    let made = fixture.at("HEAD");
    let status = fixture.status();
    fixture.ask_reset(cx, "HEAD~1");
    assert!(fixture.label(cx, "reset-erased").is_none());
    fixture.click(cx, "--hard");
    let erased = fixture.label(cx, "reset-erased").unwrap();
    assert_eq!(erased, "Changes erased, staged or not\nREADME.md");
    assert!(fixture.label(cx, "reset-replaced").is_none());
    let button = fixture.label(cx, "prompt-confirm");
    assert_eq!(button.as_deref(), Some("Erase Everything"));
    fixture.press(cx, "enter");
    assert_eq!(fixture.at("main"), made, "Enter alone erases nothing");
    fixture.click(cx, "prompt-confirm");
    assert_ne!(fixture.at("main"), made);
    assert_eq!(fixture.status(), ["?? free.txt"]);
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), made);
    assert_eq!(fixture.status(), status);
    assert_eq!(read(&fixture, "README.md"), "staged\nnot staged\n");
    assert_eq!(fixture.said(cx).as_deref(), Some("Everything put back"));
    // The choice is not kept for the next time.
    fixture.ask_reset(cx, "HEAD~1");
    assert_eq!(fixture.choices(cx)[0], "◉ Keep them, staged --soft");
    assert_eq!(fixture.choices(cx)[3], "○ Erase Everything --hard");
}

#[gpui_kit::test]
fn on_the_current_commit_only_the_changes_are_erased(cx: &mut TestAppContext) {
    let fixture = open(cx, before_erasing);
    let (made, status) = (fixture.at("HEAD"), fixture.status());
    assert_eq!(fixture.pick(cx, ERASE), None);
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Erase the uncommitted changes?"));
    assert_eq!(fixture.choices(cx), ["◉ Erase Everything --hard"]);
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.status(), ["?? free.txt"]);
    assert_eq!(
        fixture.said(cx).as_deref(),
        Some("Uncommitted changes erased")
    );
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
    assert_eq!(fixture.status(), status);
}

#[gpui_kit::test]
fn files_replaced_for_good_are_shown_apart(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        before_erasing(demo);
        std::fs::write(demo.join(".git/info/exclude"), "two.txt\n").unwrap();
        std::fs::write(demo.join("two.txt"), "secret\n").unwrap();
    });
    let made = fixture.at("HEAD");
    fixture.ask_reset(cx, "later");
    assert!(fixture.label(cx, "reset-replaced").is_none());
    fixture.click(cx, "--hard");
    let replaced = fixture.label(cx, "reset-replaced").unwrap();
    assert!(replaced.ends_with("\ntwo.txt"), "{replaced}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(read(&fixture, "two.txt"), "two\n");
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
}

#[gpui_kit::test]
fn a_file_that_appears_after_the_question_stops_everything(cx: &mut TestAppContext) {
    let fixture = open(cx, before_erasing);
    let (made, status) = (fixture.at("HEAD"), fixture.status());
    fixture.ask_reset(cx, "later");
    fixture.click(cx, "--hard");
    std::fs::write(fixture.demo.join("two.txt"), "just written\n").unwrap();
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("main"), made);
    assert_eq!(read(&fixture, "two.txt"), "just written\n");
    assert_eq!(fixture.status().len(), status.len() + 1);
    let files = fixture.label(cx, ("notification-files", 0usize));
    assert_eq!(files.as_deref(), Some("two.txt"));
}

#[gpui_kit::test]
fn an_undo_refused_can_be_asked_again(cx: &mut TestAppContext) {
    let fixture = open(cx, before_erasing);
    let status = fixture.status();
    fixture.pick(cx, ERASE);
    fixture.click(cx, "prompt-confirm");
    std::fs::write(fixture.demo.join("README.md"), "since\n").unwrap();
    fixture.undo(cx);
    assert_eq!(read(&fixture, "README.md"), "since\n");
    assert_eq!(fixture.said(cx).as_deref(), Some("The undo failed"));
    git(&fixture.demo, &["checkout", "-q", "README.md"]);
    fixture.undo(cx);
    assert_eq!(fixture.status(), status);
}

impl Fixture {
    fn ask(
        &self,
        cx: &mut TestAppContext,
        ask: impl FnOnce(&mut RepoView, &mut gpui_kit::Window, &mut gpui_kit::Context<RepoView>),
    ) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| ask(view, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_branch_deleted_with_its_commits_is_brought_back(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        git(demo, &["switch", "-q", "-c", "side"]);
        git(demo, &["commit", "-q", "--allow-empty", "-m", "Only here"]);
        git(demo, &["switch", "-q", "main"]);
        git(demo, &["config", "branch.side.remote", "."]);
        git(demo, &["config", "branch.side.merge", "refs/heads/main"]);
    });
    let at = fixture.at("side");
    fixture.ask(cx, |view, window, cx| view.ask_delete("side", window, cx));
    let list = fixture.label(cx, "prompt-list");
    assert_eq!(list, Some(format!("{} Only here", &at[..7])));
    let warning = fixture.label(cx, "prompt-warning");
    assert_eq!(warning.as_deref(), Some("1 commit is on this branch only."));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(git(&fixture.demo, &["branch", "--list", "side"]), "");
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("side"), at);
    let merge = git(&fixture.demo, &["config", "branch.side.merge"]);
    assert_eq!(merge, "refs/heads/main");
    assert_eq!(fixture.said(cx).as_deref(), Some("Branch put back"));
}

#[gpui_kit::test]
fn commits_kept_elsewhere_are_not_counted_as_lost(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        for (branch, keeper) in [
            ("on-a-remote", "refs/remotes/origin/kept"),
            ("on-a-tag", "refs/tags/kept"),
            ("on-a-branch", "refs/heads/kept"),
        ] {
            git(demo, &["switch", "-q", "-c", branch, "main"]);
            git(demo, &["commit", "-q", "--allow-empty", "-m", branch]);
            git(demo, &["update-ref", keeper, "HEAD"]);
        }
        git(demo, &["switch", "-q", "main"]);
    });
    for branch in ["on-a-remote", "on-a-tag", "on-a-branch"] {
        fixture.ask(cx, |view, window, cx| view.ask_delete(branch, window, cx));
        assert_eq!(fixture.label(cx, "prompt-warning"), None, "{branch}");
        fixture.click(cx, "prompt-confirm");
        assert_eq!(git(&fixture.demo, &["branch", "--list", branch]), "");
    }
}

#[gpui_kit::test]
fn a_dropped_stash_is_brought_back(cx: &mut TestAppContext) {
    let fixture = open(cx, clean);
    let stash = cx.update(|cx| {
        let refs = &fixture.view.read(cx).snapshot().unwrap().refs;
        refs.iter().find(|r| r.name == "stash@{0}").cloned()
    });
    let stash = stash.unwrap();
    let before = git(&fixture.demo, &["stash", "list"]);
    fixture.ask(cx, |view, window, cx| view.ask_drop(&stash, window, cx));
    fixture.click(cx, "prompt-confirm");
    assert_ne!(git(&fixture.demo, &["stash", "list"]), before);
    fixture.undo(cx);
    assert_eq!(git(&fixture.demo, &["stash", "list"]), before);
    assert_eq!(
        fixture.said(cx).as_deref(),
        Some("Stash put back, first in the list")
    );
}

impl Fixture {
    fn redo(&self, cx: &mut TestAppContext) {
        self.ask(cx, |view, window, cx| view.redo_last(window, cx));
        cx.run_until_parked();
        self.reload(cx);
    }

    fn head(&self) -> String {
        git(&self.demo, &["rev-parse", "--abbrev-ref", "HEAD"])
    }

    fn run(&self, cx: &mut TestAppContext, action: GitAction) {
        self.update(cx, |view, cx| view.run_action(action, cx));
        self.reload(cx);
    }
}

#[gpui_kit::test]
fn a_commit_undone_is_put_again_with_its_message_gone(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    let before = fixture.at("HEAD");
    fixture.redo(cx);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to redo"));
    fixture.commit(cx, "Change the README");
    let after = fixture.at("HEAD");
    fixture.undo(cx);
    assert_eq!(fixture.at("HEAD"), before);
    // What is staged meanwhile stays so.
    std::fs::write(fixture.demo.join("later.txt"), "later\n").unwrap();
    git(&fixture.demo, &["add", "later.txt"]);
    fixture.reload(cx);
    let last = (0..20usize)
        .rev()
        .find(|id| fixture.label(cx, ("notification-title", *id)).is_some())
        .unwrap();
    fixture.click(cx, ("notification-redo", last));
    assert_eq!(fixture.at("HEAD"), after);
    assert_eq!(fixture.status(), ["A  later.txt"]);
    assert_eq!(fixture.draft(cx), Draft::default());
    assert_eq!(fixture.said(cx).as_deref(), Some("Done again"));
    // One step back and forth, as many times as wanted.
    fixture.undo(cx);
    assert_eq!(fixture.at("HEAD"), before);
    fixture.redo(cx);
    assert_eq!(fixture.at("HEAD"), after);
}

#[gpui_kit::test]
fn a_repository_that_moved_since_has_nothing_to_redo(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    fixture.commit(cx, "Change the README");
    fixture.undo(cx);
    let args = ["commit", "-q", "-m", "Made elsewhere"];
    git(&fixture.demo, &args);
    let elsewhere = fixture.at("HEAD");
    fixture.reload(cx);
    fixture.redo(cx);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to redo"));
    assert_eq!(fixture.at("HEAD"), elsewhere);
}

#[gpui_kit::test]
fn a_checkout_is_undone_and_done_again(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        git(demo, &["branch", "side", "HEAD~1"]);
    });
    let status = fixture.status();
    let branch = "side".to_owned();
    fixture.run(cx, GitAction::Switch { branch });
    assert_eq!(fixture.head(), "side");
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.head(), "main");
    assert_eq!(fixture.said(cx).as_deref(), Some("Checkout undone"));
    fixture.redo(cx);
    assert_eq!(fixture.head(), "side");
    // From the commit of a tag, back to the branch.
    let at = CommitId::new(fixture.at("main~2"));
    let tag = "v0".to_owned();
    fixture.run(
        cx,
        GitAction::Detach {
            tag,
            at: at.clone(),
        },
    );
    assert_eq!(fixture.head(), "HEAD");
    fixture.undo(cx);
    assert_eq!(fixture.head(), "side");
    fixture.redo(cx);
    assert_eq!(
        (fixture.head(), fixture.at("HEAD")),
        ("HEAD".into(), at.to_string())
    );
    assert_eq!(fixture.status(), status, "the changed files came along");
}

#[gpui_kit::test]
fn changed_files_in_the_way_keep_a_checkout_as_it_is(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        git(demo, &["stash", "-q"]);
        git(demo, &["switch", "-q", "-c", "side"]);
        std::fs::write(demo.join("README.md"), "side\n").unwrap();
        git(demo, &["commit", "-q", "-a", "-m", "Side"]);
        git(demo, &["switch", "-q", "main"]);
    });
    let branch = "side".to_owned();
    fixture.run(cx, GitAction::Switch { branch });
    std::fs::write(fixture.demo.join("README.md"), "typing\n").unwrap();
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.head(), "side");
    assert_eq!(read(&fixture, "README.md"), "typing\n");
    git(&fixture.demo, &["checkout", "-q", "README.md"]);
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.head(), "main");
}

#[gpui_kit::test]
fn a_reset_and_what_was_deleted_are_done_again(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        clean(demo);
        git(demo, &["branch", "side"]);
        git(demo, &["tag", "v9"]);
    });
    let (from, to) = (fixture.at("HEAD"), fixture.at("HEAD~1"));
    let reset = GitAction::ResetBranch {
        branch: "main".to_owned(),
        from: CommitId::new(&from),
        to: CommitId::new(&to),
        mode: fluxio_git::reset::ResetMode::Soft,
        replaced: Vec::new(),
    };
    let branch = GitAction::Delete {
        branch: "side".to_owned(),
        at: CommitId::new(&from),
    };
    let tag = GitAction::DeleteTag {
        name: "v9".to_owned(),
        object: CommitId::new(&from),
    };
    let stash = GitAction::StashDrop {
        stash: CommitId::new(fixture.at("refs/stash")),
    };
    let state = || {
        let refs = git(&fixture.demo, &["for-each-ref"]);
        (
            refs,
            git(&fixture.demo, &["stash", "list"]),
            fixture.status(),
        )
    };
    for action in [reset, branch, tag, stash] {
        let before = state();
        fixture.run(cx, action.clone());
        let after = state();
        assert_ne!(before, after, "{action:?}");
        for _ in 0..2 {
            fixture.undo(cx);
            assert_eq!(state(), before, "{action:?}");
            fixture.redo(cx);
            assert_eq!(state(), after, "{action:?}");
        }
    }
}

#[gpui_kit::test]
fn the_keys_undo_and_do_again_outside_of_the_texts(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    cx.update(fluxio_app::ui::actions::bind_keys);
    let before = fixture.at("HEAD");
    fixture.commit(cx, "Change the README");
    let after = fixture.at("HEAD");
    fixture.click(cx, ("commit-row", 0usize));
    fixture.press(cx, "secondary-z");
    fixture.reload(cx);
    assert_eq!(fixture.at("HEAD"), before);
    fixture.press(cx, "secondary-shift-z");
    fixture.reload(cx);
    assert_eq!(fixture.at("HEAD"), after);
    // In a text, the key is for the text.
    std::fs::write(fixture.demo.join("later.txt"), "later\n").unwrap();
    fixture.reload(cx);
    fixture.update(cx, |view, cx| view.select_working(cx));
    fixture.type_title(cx, "Words");
    fixture.press(cx, "secondary-z");
    fixture.reload(cx);
    assert_eq!(fixture.at("HEAD"), after);
}
