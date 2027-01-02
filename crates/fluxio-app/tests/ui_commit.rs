mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{choose_in_menu, git, make_demo, open_repo};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::settings::{Draft, Settings};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, TestAppContext,
};

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn use_git(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(|_| GitPrograms {
                lfs: None,
                programs: vec![GitProgram {
                    path: "git".into(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
}

/// Opens the demo, with an author, after `prepare` changed its files; shows them if there are any.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    for (key, value) in [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "false"),
    ] {
        git(&demo, &["config", key, value]);
    }
    prepare(&demo);
    let (handle, view) = reopen(cx, dir.path(), &demo);
    let fixture = Fixture {
        dir,
        demo,
        handle,
        view,
    };
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.select_working(cx)));
    cx.run_until_parked();
    fixture
}

fn reopen(cx: &mut TestAppContext, dir: &Path, demo: &Path) -> (AnyWindowHandle, Entity<RepoView>) {
    let reader = Arc::new(GixRepository::open(demo).unwrap());
    let opened = open_repo(cx, reader, demo, &dir.join("settings"));
    use_git(cx);
    opened
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_in(&self, cx: &mut TestAppContext, label: &str, text: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
            window.render_frame(cx);
            window.input(text, cx);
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

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn draft(&self, cx: &mut TestAppContext) -> Draft {
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.update(|cx| self.view.read(cx).commit_draft(cx))
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.demo, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }

    fn last_message(&self) -> String {
        git(&self.demo, &["log", "-1", "--format=%B"])
    }
}

fn draft(title: &str, body: &str) -> Draft {
    Draft {
        title: title.into(),
        body: body.into(),
    }
}

fn edit(demo: &Path) {
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    std::fs::write(demo.join("new.txt"), "new\n").unwrap();
}

#[gpui_kit::test]
fn the_sign_of_a_file_is_alone_in_a_square_button(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let button = cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(("stage-file", 0usize)).bounds().size
    });
    let button = button.unwrap();
    assert_eq!(button.width, button.height);
}

#[gpui_kit::test]
fn files_are_staged_and_unstaged_one_by_one_or_all_at_once(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let first = fixture.label(cx, ("stage-file", 0usize));
    assert_eq!(first.as_deref(), Some("Stage README.md"));
    fixture.click(cx, ("stage-file", 0usize));
    assert_eq!(fixture.status(), ["M  README.md", "?? new.txt"]);
    // The button does not open the file it is next to.
    assert_eq!(fixture.label(cx, "diff-view"), None);
    let staged = fixture.label(cx, ("staged-file", 0usize));
    assert_eq!(staged.as_deref(), Some("README.md"));
    fixture.click(cx, "stage-all");
    assert_eq!(fixture.status(), ["M  README.md", "A  new.txt"]);
    fixture.click(cx, ("unstage-file", 1usize));
    assert_eq!(fixture.status(), ["M  README.md", "?? new.txt"]);
    fixture.click(cx, "unstage-all");
    assert_eq!(fixture.status(), [" M README.md", "?? new.txt"]);
}

#[gpui_kit::test]
fn quick_clicks_are_all_done(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    cx.update(|cx| {
        fixture.view.update(cx, |view, cx| {
            let area = fluxio_core::ChangeArea::Unstaged;
            view.toggle_staged(area, "README.md", cx);
            view.toggle_staged(area, "new.txt", cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(fixture.status(), ["M  README.md", "A  new.txt"]);
}

#[gpui_kit::test]
fn unstaging_a_renamed_file_restores_both_names(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["mv", "README.md", "READ.md"]);
    });
    fixture.click(cx, ("unstage-file", 0usize));
    assert_eq!(fixture.status(), [" D README.md", "?? READ.md"]);
}

#[gpui_kit::test]
fn a_commit_needs_a_title_and_a_staged_file(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let before = fixture.last_message();
    assert_eq!(
        fixture.label(cx, "commit-button").as_deref(),
        Some("Commit")
    );
    fixture.type_title(cx, "Change the README");
    fixture.click(cx, "commit-button");
    assert_eq!(fixture.last_message(), before, "nothing is staged");
    fixture.click(cx, ("stage-file", 0usize));
    let label = fixture.label(cx, "commit-button");
    assert_eq!(label.as_deref(), Some("Commit 1 file"));
    fixture.type_in(cx, "Description (optional)", "Because.");
    fixture.click(cx, "commit-button");
    assert_eq!(fixture.last_message(), "Change the README\n\nBecause.");
    assert_eq!(fixture.status(), ["?? new.txt"]);
    assert_eq!(fixture.draft(cx), Draft::default());
    cx.update(|cx| assert!(fixture.view.read(cx).on_working(), "a file is left"));
}

#[gpui_kit::test]
fn the_keyboard_commits_and_the_new_commit_is_selected(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Everything");
    let keys = "secondary-enter";
    cx.update_window(fixture.handle, |_, window, cx| window.press(keys, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(fixture.last_message(), "Everything");
    cx.update(|cx| {
        let view = fixture.view.read(cx);
        assert!(!view.on_working());
        let row = view.selected_row().unwrap();
        assert_eq!(view.snapshot().unwrap().commits[row].summary, "Everything");
    });
}

#[gpui_kit::test]
fn a_refused_commit_keeps_the_message(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Refused");
    // As if another git was at work.
    std::fs::write(fixture.demo.join(".git/index.lock"), "").unwrap();
    fixture.click(cx, "commit-button");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The commit failed"));
    fixture.click(cx, ("notification-close", 0usize));
    assert_eq!(fixture.draft(cx), draft("Refused", ""));
}

#[gpui_kit::test]
fn the_message_is_found_again_at_the_next_launch(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.type_title(cx, "Half written");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let (_, view) = reopen(cx, fixture.dir.path(), &fixture.demo);
    cx.update(|cx| assert_eq!(view.read(cx).commit_draft(cx), draft("Half written", "")));
}

#[gpui_kit::test]
fn an_amend_takes_the_last_message_and_gives_the_draft_back(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.type_title(cx, "Next one");
    fixture.click(cx, "commit-amend");
    assert_eq!(fixture.draft(cx), draft("Local work not pushed", ""));
    assert_eq!(fixture.label(cx, "commit-pushed"), None);
    fixture.click(cx, "commit-amend");
    assert_eq!(fixture.draft(cx), draft("Next one", ""));

    fixture.click(cx, "commit-amend");
    fixture.click(cx, ("stage-file", 0usize));
    let parent = git(&fixture.demo, &["rev-parse", "HEAD~1"]);
    assert_eq!(fixture.label(cx, "commit-button").as_deref(), Some("Amend"));
    fixture.click(cx, "commit-button");
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD~1"]), parent);
    assert_eq!(git(&fixture.demo, &["show", "HEAD:README.md"]), "changed");
    assert_eq!(fixture.draft(cx), draft("Next one", ""));
    cx.update(|cx| assert!(!fixture.view.read(cx).is_amending()));
    let saved = Settings::load(&fixture.dir.path().join("settings"));
    assert_eq!(
        saved.drafts.get(&fixture.demo),
        Some(&draft("Next one", ""))
    );
}

#[gpui_kit::test]
fn amending_a_pushed_commit_is_announced(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["reset", "-q", "--hard", "origin/main"]);
        edit(demo);
    });
    fixture.click(cx, "commit-amend");
    assert!(fixture.label(cx, "commit-pushed").is_some());
}

#[gpui_kit::test]
fn the_message_is_amended_without_any_changed_file(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    assert_eq!(fixture.label(cx, "commit-form"), None);
    cx.update(|cx| {
        fixture
            .view
            .update(cx, |view, cx| view.amend_last_commit(cx))
    });
    cx.run_until_parked();
    assert_eq!(fixture.draft(cx), draft("Local work not pushed", ""));
    fixture.type_in(cx, "Description (optional)", "More words.");
    fixture.click(cx, "commit-button");
    let message = "Local work not pushed\n\nMore words.";
    assert_eq!(fixture.last_message(), message);
    assert_eq!(fixture.label(cx, "commit-form"), None);
    cx.update(|cx| assert!(fixture.view.read(cx).selected_row().is_some()));
}

#[gpui_kit::test]
fn a_commit_made_elsewhere_ends_the_amend(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.type_title(cx, "Mine");
    fixture.click(cx, "commit-amend");
    git(
        &fixture.demo,
        &["commit", "-q", "--allow-empty", "-m", "Elsewhere"],
    );
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    cx.update(|cx| assert!(!fixture.view.read(cx).is_amending()));
    assert_eq!(fixture.draft(cx), draft("Mine", ""));
}

impl Fixture {
    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(key, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// Chooses an entry of the menu opened by a right click.
    fn choose(&self, cx: &mut TestAppContext, target: impl Into<ElementId>, entry: &str) {
        let target = target.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(target, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn stashes(&self) -> Vec<String> {
        let list = git(&self.demo, &["stash", "list", "--format=%s"]);
        list.lines().map(str::to_owned).collect()
    }
}

#[gpui_kit::test]
fn the_files_are_stashed_under_a_name_then_popped(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let before = fixture.stashes();
    fixture.click(cx, "stash-push");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.input("layout test", cx)
    })
    .unwrap();
    fixture.press(cx, "enter");
    assert!(fixture.status().is_empty());
    assert_eq!(fixture.stashes()[0], "On main: layout test");
    assert_eq!(fixture.label(cx, "working-row"), None);

    fixture.choose(cx, "ref:stash@{0}", "Pop");
    assert_eq!(fixture.status(), [" M README.md", "?? new.txt"]);
    assert_eq!(fixture.stashes(), before);
}

#[gpui_kit::test]
fn a_stash_needs_no_name_and_is_applied_from_the_graph(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let count = fixture.stashes().len();
    fixture.click(cx, "stash-push");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.stashes().len(), count + 1);
    fixture.choose(cx, ("commit-row", 0usize), "Apply");
    assert_eq!(fixture.status(), [" M README.md", "?? new.txt"]);
    assert_eq!(fixture.stashes().len(), count + 1);
}

#[gpui_kit::test]
fn a_drop_is_confirmed(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    let before = fixture.stashes();
    fixture.choose(cx, "ref:stash@{0}", "Drop…");
    fixture.press(cx, "escape");
    assert_eq!(fixture.stashes(), before);
    fixture.choose(cx, "ref:stash@{0}", "Drop…");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.stashes(), before[1..]);
}

#[gpui_kit::test]
fn a_stash_is_renamed_and_shown_under_its_name(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["stash", "clear"]);
        for text in ["one", "two", "three"] {
            edit(demo);
            std::fs::write(demo.join("README.md"), text).unwrap();
            git(demo, &["stash", "push", "-q", "-u", "-m", text]);
        }
        edit(demo);
        git(demo, &["stash", "push", "-q"]);
    });
    let names = |cx: &mut TestAppContext| {
        ["ref:stash@{0}", "ref:stash@{1}", "ref:stash@{2}"].map(|id| fixture.label(cx, id).unwrap())
    };
    // The newest has no name.
    assert_eq!(names(cx), ["stash@{0}", "three", "two"]);
    fixture.click(cx, "ref:stash@{2}");
    let files = fixture.label(cx, "detail-summary");
    assert_eq!(files.as_deref(), Some("1 added, 1 modified"));
    fixture.click(cx, "rename-stash");
    fixture.press(cx, "enter");
    assert!(fixture.label(cx, "prompt-title").is_some(), "same name");
    fixture.press(cx, "end");
    cx.update_window(fixture.handle, |_, window, cx| window.input(" bis", cx))
        .unwrap();
    fixture.press(cx, "enter");
    assert_eq!(names(cx), ["stash@{0}", "three", "two bis"]);
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Stash renamed"));
    // It is still the selected one.
    let message = fixture.label(cx, "detail-message");
    assert_eq!(message.as_deref(), Some("two bis"));
    // Its panel has the same words as the menu.
    fixture.click(cx, "ref:main");
    fixture.choose(cx, "ref:stash@{0}", "Rename…");
    cx.update_window(fixture.handle, |_, window, cx| window.input("last", cx))
        .unwrap();
    fixture.press(cx, "enter");
    assert_eq!(names(cx), ["last", "three", "two bis"]);
}

#[gpui_kit::test]
fn files_are_taken_from_a_stash_that_stays(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["stash", "clear"]);
        edit(demo);
        std::fs::write(demo.join("other.txt"), "other\n").unwrap();
        git(demo, &["stash", "push", "-q", "-u", "-m", "kept"]);
        std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    });
    fixture.click(cx, "ref:stash@{0}");
    // README.md has changes: they go to a stash first.
    fixture.click(cx, ("take-from-stash", 0usize));
    let title = fixture.label(cx, "prompt-title");
    let expected = "README.md already has changes in progress";
    assert_eq!(title.as_deref(), Some(expected));
    fixture.click(cx, "prompt-confirm");
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
    assert_eq!(fixture.status(), [" M README.md"]);
    assert_eq!(fixture.stashes().len(), 2);
    let taken = fixture.label(cx, ("taken-from-stash", 0usize));
    assert_eq!(taken.as_deref(), Some("✓ taken"));

    let pick = |cx: &mut TestAppContext, row: usize| {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let keys = Modifiers::secondary_key(cx);
            window.change_modifiers(keys, cx);
            window.click(("detail-file", row), cx);
            window.change_modifiers(Modifiers::default(), cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    pick(cx, 1);
    pick(cx, 2);
    let button = fixture.label(cx, "take-chosen-from-stash");
    assert_eq!(button.as_deref(), Some("Take 2 files"));
    fixture.click(cx, "take-chosen-from-stash");
    let status = fixture.status();
    assert_eq!(status, [" M README.md", "?? new.txt", "?? other.txt"]);
    assert_eq!(fixture.label(cx, "take-chosen-from-stash"), None);
}

#[gpui_kit::test]
fn a_stash_in_conflict_names_the_files_and_stays(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["stash", "clear"]);
        std::fs::write(demo.join("README.md"), "stashed\n").unwrap();
        git(demo, &["stash", "push", "-q"]);
        std::fs::write(demo.join("README.md"), "committed\n").unwrap();
        git(demo, &["commit", "-q", "-am", "Other"]);
    });
    fixture.choose(cx, "ref:stash@{0}", "Pop");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The stash is in conflict"));
    let files = fixture.label(cx, ("notification-files", 0usize));
    assert_eq!(files.as_deref(), Some("README.md"));
    assert_eq!(fixture.stashes().len(), 1);
}

/// Opens the diff of `README.md`, changed in two places far apart, one after the other.
fn open_two_hunks(cx: &mut TestAppContext) -> Fixture {
    let text = |first: &str, last: &str| {
        let middle: String = (0..30).map(|i| format!("{i}\n")).collect();
        format!("{first}\n{middle}{last}\n")
    };
    let fixture = open(cx, |demo| {
        std::fs::write(demo.join("README.md"), text("first", "last")).unwrap();
        git(demo, &["commit", "-q", "-am", "Long file"]);
        std::fs::write(demo.join("README.md"), text("FIRST", "LAST\nEND")).unwrap();
    });
    fixture.click(cx, ("unstaged-file", 0usize));
    fixture
}

impl Fixture {
    /// Changed lines of the index, as `+text` or `-text`.
    fn staged_lines(&self) -> Vec<String> {
        let diff = git(&self.demo, &["diff", "--cached", "--unified=0"]);
        let lines = diff.lines().skip_while(|line| !line.starts_with("@@"));
        let lines = lines.filter(|line| line.starts_with(['+', '-']));
        lines.map(str::to_owned).collect()
    }
}

#[gpui_kit::test]
fn a_hunk_is_staged_then_unstaged_from_the_diff(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    let button = fixture.label(cx, ("take-hunk", 0usize));
    assert_eq!(button.as_deref(), Some("Stage hunk"));
    fixture.click(cx, ("take-hunk", 0usize));
    assert_eq!(fixture.staged_lines(), ["-first", "+FIRST"]);
    // The other hunk is still there to take; the file leaves the group with it.
    assert_eq!(fixture.label(cx, ("take-hunk", 1usize)), None);
    fixture.click(cx, ("take-hunk", 0usize));
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(fixture.label(cx, "diff-view"), None);

    fixture.click(cx, ("staged-file", 0usize));
    let button = fixture.label(cx, ("take-hunk", 1usize));
    assert_eq!(button.as_deref(), Some("Unstage hunk"));
    fixture.click(cx, ("take-hunk", 0usize));
    assert_eq!(fixture.staged_lines(), ["-last", "+LAST", "+END"]);
}

#[gpui_kit::test]
fn selected_lines_are_staged_in_both_layouts(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    let rows = |cx: &mut TestAppContext, id: &'static str, text: &str| {
        (0..40usize)
            .find(|row| fixture.label(cx, (id, *row)).as_deref() == Some(text))
            .unwrap()
    };
    let end = rows(cx, "diff-line", "END");
    fixture.click(cx, ("diff-line", end));
    let bar = fixture.label(cx, "line-selection");
    assert_eq!(bar.as_deref(), Some("1 line selected"));
    // Escape gives the selection up, not the diff.
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, "line-selection"), None);
    assert!(fixture.label(cx, "diff-view").is_some());
    fixture.click(cx, ("diff-line", end));
    fixture.click(cx, "take-lines");
    assert_eq!(fixture.staged_lines(), ["+END"]);

    fixture.click(cx, "diff-layout-split");
    let first = rows(cx, "diff-old", "first");
    fixture.click(cx, ("diff-old", first));
    fixture.click(cx, ("diff-new", first));
    fixture.click(cx, "take-lines");
    assert_eq!(fixture.staged_lines(), ["-first", "+FIRST", "+END"]);
}

#[gpui_kit::test]
fn shift_selects_every_changed_line_in_between(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    cx.update(|cx| {
        fixture.view.update(cx, |view, cx| {
            let last = view.diff_document().unwrap().diff.hunks[1].lines.len() - 1;
            view.select_line((0, 0), false, cx);
            view.select_line((1, last), true, cx);
        })
    });
    let bar = fixture.label(cx, "line-selection");
    assert_eq!(bar.as_deref(), Some("5 lines selected"));
}

#[gpui_kit::test]
fn a_commit_has_lines_to_revert_and_none_to_stage(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.click(cx, ("detail-file", 0usize));
    assert!(fixture.label(cx, ("diff-hunk", 0usize)).is_some());
    let hunk = fixture.label(cx, ("take-hunk", 0usize));
    assert_eq!(hunk.as_deref(), Some("Revert hunk"));
    assert_eq!(fixture.label(cx, ("discard-hunk", 0usize)), None);
}

#[gpui_kit::test]
fn a_file_saved_meanwhile_is_not_staged_by_mistake(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    // Not read again yet: the diff on screen is the old one.
    std::fs::write(fixture.demo.join("README.md"), "all new\n").unwrap();
    fixture.click(cx, ("take-hunk", 0usize));
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The stage failed"));
    assert!(fixture.staged_lines().is_empty());
}

#[gpui_kit::test]
fn one_file_is_discarded_after_a_confirmation(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.choose(cx, ("unstaged-file", 0usize), "Discard…");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Discard README.md?"));
    fixture.press(cx, "escape");
    assert_eq!(fixture.status(), [" M README.md", "?? new.txt"]);
    fixture.choose(cx, ("unstaged-file", 0usize), "Discard…");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.status(), ["?? new.txt"]);
    fixture.choose(cx, ("unstaged-file", 0usize), "Discard…");
    fixture.click(cx, "prompt-confirm");
    assert!(fixture.status().is_empty());
    assert!(!fixture.demo.join("new.txt").exists());
}

#[gpui_kit::test]
fn discarding_everything_keeps_what_is_staged(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        edit(demo);
        git(demo, &["add", "-A"]);
        std::fs::write(demo.join("README.md"), "later\n").unwrap();
        std::fs::write(demo.join("other.txt"), "other\n").unwrap();
    });
    fixture.click(cx, "discard-all");
    fixture.click(cx, "prompt-cancel");
    assert_eq!(
        fixture.status(),
        ["MM README.md", "A  new.txt", "?? other.txt"]
    );
    fixture.click(cx, "discard-all");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.status(), ["M  README.md", "A  new.txt"]);
    let kept = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(kept, "changed\n");
    // Nothing is left to discard, and a staged file has no such entry.
    assert_eq!(fixture.label(cx, "discard-all"), None);
}

#[gpui_kit::test]
fn a_diff_takes_the_keyboard_back_after_a_question(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        edit(demo);
        git(demo, &["add", "-A"]);
        std::fs::write(demo.join("other.txt"), "other\n").unwrap();
    });
    fixture.click(cx, ("staged-file", 0usize));
    fixture.click(cx, "discard-all");
    fixture.click(cx, "prompt-confirm");
    assert!(fixture.label(cx, "diff-view").is_some());
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, "diff-view"), None);
}

impl Fixture {
    /// Moves the pointer over a line, which shows the button of its margin, then clicks it.
    fn click_margin(&self, cx: &mut TestAppContext, line: &'static str, row: usize) {
        let button = ElementId::Name(format!("take-{line}-{row}").into());
        cx.update_window(self.handle, |_, window, cx| {
            window.pointer_move(gpui_kit::Point::default(), None, cx);
            window.render_frame(cx);
            assert!(!window.find(button.clone()).visible());
            let over = window.find((line, row)).bounds().center();
            window.pointer_move(over, None, cx);
            window.render_frame(cx);
            assert!(window.find(button.clone()).visible());
            window.click(button, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn the_margin_stages_and_unstages_one_line(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    let row = |cx: &mut TestAppContext, id: &'static str, text: &str| {
        (0..40usize)
            .find(|row| fixture.label(cx, (id, *row)).as_deref() == Some(text))
            .unwrap()
    };
    let margin = |row: usize, id: &str| ElementId::Name(format!("take-{id}-{row}").into());
    let end = row(cx, "diff-line", "END");
    assert_eq!(
        fixture.label(cx, margin(end, "diff-line")).as_deref(),
        Some("Stage line")
    );
    fixture.click_margin(cx, "diff-line", end);
    assert_eq!(fixture.staged_lines(), ["+END"]);
    assert_eq!(fixture.label(cx, "line-selection"), None, "not selected");
    // A line that did not change has nothing in its margin.
    let same = row(cx, "diff-line", "1");
    assert_eq!(fixture.label(cx, margin(same, "diff-line")), None);

    // Side by side, each side has its own; a selected line takes the others along.
    fixture.click(cx, "diff-layout-split");
    let first = row(cx, "diff-old", "first");
    fixture.click(cx, ("diff-old", first));
    fixture.click(cx, ("diff-new", first));
    fixture.click_margin(cx, "diff-new", first);
    assert_eq!(fixture.staged_lines(), ["-first", "+FIRST", "+END"]);

    fixture.press(cx, "escape");
    fixture.click(cx, ("staged-file", 0usize));
    fixture.click(cx, "diff-layout-unified");
    let end = row(cx, "diff-line", "END");
    let label = fixture.label(cx, margin(end, "diff-line"));
    assert_eq!(label.as_deref(), Some("Unstage line"));
    fixture.click_margin(cx, "diff-line", end);
    assert_eq!(fixture.staged_lines(), ["-first", "+FIRST"]);
}

fn on_origin(demo: &Path) -> String {
    let origin = demo.parent().unwrap().join("origin.git");
    git(&origin, &["log", "-1", "--format=%s", "main"])
}

impl Fixture {
    /// The title of each message shown.
    fn told(&self, cx: &mut TestAppContext) -> Vec<String> {
        let titles = (0..5usize).filter_map(|i| self.label(cx, ("notification-title", i)));
        titles.collect()
    }
}

#[gpui_kit::test]
fn a_commit_is_pushed_in_one_gesture(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.click(cx, ("stage-file", 0usize));
    fixture.type_title(cx, "First");
    choose_in_menu(cx, fixture.handle, "commit-menu", "Commit and Push");
    assert_eq!(on_origin(&fixture.demo), "First");
    assert_eq!(fixture.told(cx), ["Commit and push done"]);
    let text = fixture.label(cx, ("notification-text", 1usize));
    assert_eq!(text.as_deref(), Some("2 commits sent to origin/main."));

    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Second");
    fixture.press(cx, "secondary-shift-enter");
    assert_eq!(on_origin(&fixture.demo), "Second");
    assert_eq!(fixture.draft(cx), Draft::default());

    // A push asked later is a push only.
    git(
        &fixture.demo,
        &["commit", "-q", "--allow-empty", "-m", "Third"],
    );
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    fixture.click(cx, "push");
    assert_eq!(fixture.told(cx).last().unwrap(), "Push done");
}

#[gpui_kit::test]
fn nothing_is_pushed_when_the_commit_fails(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let before = on_origin(&fixture.demo);
    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Refused");
    let lock = fixture.demo.join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();
    fixture.press(cx, "secondary-shift-enter");
    assert_eq!(fixture.told(cx), ["The commit failed"]);
    std::fs::remove_file(&lock).unwrap();
    // The one made later with the other key stays here.
    fixture.click(cx, "commit-title");
    fixture.press(cx, "secondary-enter");
    assert_eq!(fixture.last_message(), "Refused");
    assert_eq!(on_origin(&fixture.demo), before);
}

#[gpui_kit::test]
fn a_commit_that_cannot_be_pushed_is_kept(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let gone = ["remote", "set-url", "origin", "/gone/origin.git"];
    git(&fixture.demo, &gone);
    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Kept");
    fixture.press(cx, "secondary-shift-enter");
    assert_eq!(fixture.last_message(), "Kept");
    assert_eq!(fixture.told(cx), ["Commit done, but not pushed"]);
}

#[gpui_kit::test]
fn a_commit_is_not_pushed_when_the_question_is_closed(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        edit(demo);
        git(
            demo,
            &["switch", "-q", "--track", "-c", "started", "origin/main"],
        );
    });
    fixture.click(cx, "stage-all");
    fixture.type_title(cx, "Mine");
    fixture.press(cx, "secondary-shift-enter");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Where should started go?"));
    fixture.click(cx, "prompt-cancel");
    assert_eq!(fixture.told(cx), ["Commit done"]);
    let origin = fixture.demo.parent().unwrap().join("origin.git");
    let sent = ["for-each-ref", "refs/heads/started"];
    assert_eq!(git(&origin, &sent), "");
}

#[gpui_kit::test]
fn an_amend_already_pushed_or_a_lost_branch_is_not_pushed(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["push", "-q", "origin", "main"]);
        edit(demo);
    });
    let reason =
        |cx: &mut TestAppContext| cx.update(|cx| fixture.view.read(cx).commit_push_reason());
    assert_eq!(reason(cx), None);
    fixture.click(cx, "commit-amend");
    let why = "already pushed: it takes a force push";
    assert_eq!(reason(cx).as_deref(), Some(why));
    let before = git(&fixture.demo, &["rev-parse", "HEAD"]);
    fixture.press(cx, "secondary-shift-enter");
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), before);
    git(&fixture.demo, &["switch", "-q", "--detach"]);
    fixture.click(cx, "commit-amend");
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert_eq!(reason(cx).as_deref(), Some("HEAD is not on a branch"));
}

#[gpui_kit::test]
fn a_discard_is_undone_from_its_message(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    let before = fixture.status();
    fixture.click(cx, "discard-all");
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(
        text.ends_with("You can still undo it afterwards."),
        "{text}"
    );
    fixture.click(cx, "prompt-confirm");
    assert!(fixture.status().is_empty());
    let title = |cx: &mut TestAppContext| fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title(cx).as_deref(), Some("2 files discarded"));
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.status(), before);
}

#[gpui_kit::test]
fn a_discard_that_cannot_come_back_is_shown(cx: &mut TestAppContext) {
    let fixture = open(cx, edit);
    fixture.choose(cx, ("unstaged-file", 0usize), "Discard…");
    fixture.click(cx, "prompt-confirm");
    let file = fixture.demo.join("README.md");
    std::fs::write(&file, "since\n").unwrap();
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "since\n");
    let failed = (0..3usize).find(|id| {
        let button = ("notification-discarded", *id);
        fixture.label(cx, button).is_some()
    });
    let id = failed.expect("a button to see what was discarded");
    let title = fixture.label(cx, ("notification-title", id));
    assert_eq!(title.as_deref(), Some("Nothing was brought back"));
    fixture.click(cx, ("notification-discarded", id));
    let shown = fixture.label(cx, "discarded-lines").unwrap();
    assert!(shown.contains("+changed"), "{shown}");
    fixture.click(cx, "discarded-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("changed"));
    assert_eq!(fixture.label(cx, "discarded-lines"), None);
}

#[gpui_kit::test]
fn a_hunk_then_a_line_are_discarded_and_brought_back(cx: &mut TestAppContext) {
    let fixture = open_two_hunks(cx);
    let file = fixture.demo.join("README.md");
    let read = || std::fs::read_to_string(&file).unwrap();
    let before = read();
    fixture.click(cx, ("discard-hunk", 0usize));
    let text = fixture.label(cx, "prompt-text").unwrap();
    let effect = "README.md: 1 added line goes away, 1 removed line comes back.";
    assert!(text.starts_with(effect), "{text}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(read(), before.replace("FIRST", "first"));
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Hunk discarded"));
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(read(), before);
    // It is over the bar of the lines.
    fixture.click(cx, ("notification-close", 1usize));
    let end = (0..40usize)
        .find(|row| fixture.label(cx, ("diff-line", *row)).as_deref() == Some("END"))
        .unwrap();
    fixture.click(cx, ("diff-line", end));
    fixture.click(cx, "discard-lines");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(read(), before.replace("END\n", ""));
    // A staged file only leaves the index.
    fixture.click(cx, "stage-all");
    fixture.click(cx, ("staged-file", 0usize));
    assert!(fixture.label(cx, ("take-hunk", 0usize)).is_some());
    assert_eq!(fixture.label(cx, ("discard-hunk", 0usize)), None);
}
