mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, resize, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::{CommitId, RebaseAction};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// The demo on `feature/report`: five commits in a row after main's "Add config".
fn open(cx: &mut TestAppContext, branch: &str) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["switch", "-q", branch]);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn row_of(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary).unwrap()
        })
    }

    fn ref_menu(&self, cx: &mut TestAppContext, name: &str) {
        let id = ElementId::Name(format!("ref:{name}").into());
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn open_menu(&self, cx: &mut TestAppContext, summary: &str) {
        let row = self.row_of(cx, summary);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(("commit-row", row), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn has(&self, cx: &mut TestAppContext, label: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    }

    fn choose(&self, cx: &mut TestAppContext, label: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Opens the plan of the commits after `summary`.
    fn plan_from(&self, cx: &mut TestAppContext, summary: &str) {
        self.open_menu(cx, summary);
        self.choose(cx, "Interactive rebase of feature/report from here…");
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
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

    fn summaries(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let plan = view.rebase_plan().expect("plan open");
            plan.steps.iter().map(|s| s.summary.clone()).collect()
        })
    }

    fn actions(&self, cx: &mut TestAppContext) -> Vec<RebaseAction> {
        cx.update(|cx| {
            let plan = self.view.read(cx).rebase_plan().cloned().unwrap();
            plan.steps.iter().map(|s| s.action).collect()
        })
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.view.read(cx).rebase_plan().is_some())
    }

    fn log(&self) -> Vec<String> {
        let log = git(&self.demo, &["log", "--format=%s", "main..HEAD"]);
        log.lines().map(str::to_owned).collect()
    }
}

fn report(demo: &Path) -> Vec<String> {
    let log = git(demo, &["log", "--format=%s", "main..HEAD"]);
    log.lines().map(str::to_owned).collect()
}

#[gpui_kit::test]
fn the_plan_lists_the_commits_after_the_one_chosen_newest_first(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    assert_eq!(
        fixture.summaries(cx),
        [
            "Report polish",
            "Report export button",
            "Report filters",
            "Report totals"
        ]
    );
    assert_eq!(
        fixture.label(cx, "plan-title").as_deref(),
        Some("Interactive rebase of feature/report")
    );
    assert_eq!(
        fixture.label(cx, "plan-summary").as_deref(),
        Some("4 commits → 4")
    );
    assert!(fixture.label(cx, "plan-base").is_some());
    // The chosen row shows in the detail panel.
    let shown = cx.update(|cx| {
        let view = fixture.view.read(cx);
        view.detail().map(|d| d.commit.summary.clone())
    });
    assert_eq!(shown.as_deref(), Some("Report polish"));
}

#[gpui_kit::test]
fn the_entry_is_greyed_with_its_reason(cx: &mut TestAppContext) {
    let fixture = open(cx, "main");
    fixture.open_menu(cx, "Local work not pushed");
    assert!(fixture.has(
        cx,
        "Interactive rebase of main from here… — No commit comes after this one."
    ));
    fixture.press(cx, "escape");
    fixture.open_menu(cx, "Rename config");
    assert!(fixture.has(
        cx,
        "Interactive rebase of main from here… — A merge is in the range: it cannot be kept yet."
    ));
    fixture.press(cx, "escape");
    fixture.open_menu(cx, "Merge topics a, b and c");
    assert!(fixture.has(cx, "Interactive rebase of main from here…"));
}

#[gpui_kit::test]
fn keys_choose_actions_and_move_rows(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    // Squash is not offered yet.
    fixture.press(cx, "s");
    fixture.press(cx, "d");
    fixture.press(cx, "down");
    fixture.press(cx, "e");
    assert_eq!(
        fixture.actions(cx),
        [
            RebaseAction::Drop,
            RebaseAction::Edit,
            RebaseAction::Pick,
            RebaseAction::Pick
        ]
    );
    assert_eq!(
        fixture.label(cx, "plan-summary").as_deref(),
        Some("4 commits → 3 · 1 dropped · 1 stop")
    );
    fixture.press(cx, "e");
    fixture.press(cx, "p");
    fixture.press(cx, "alt-down");
    fixture.press(cx, "alt-down");
    fixture.press(cx, "alt-down");
    assert_eq!(
        fixture.summaries(cx),
        [
            "Report polish",
            "Report filters",
            "Report totals",
            "Report export button"
        ]
    );
    fixture.press(cx, "alt-up");
    assert_eq!(fixture.summaries(cx)[2], "Report export button");
}

#[gpui_kit::test]
fn start_runs_the_plan_and_shows_the_graph_again(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "d");
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert!(!fixture.is_open(cx));
    assert_eq!(
        fixture.log(),
        [
            "Report export button",
            "Report filters",
            "Report totals",
            "Report skeleton"
        ]
    );
}

#[gpui_kit::test]
fn an_untouched_plan_does_not_start(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let before = report(&fixture.demo);
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "enter");
    fixture.click(cx, "plan-start");
    assert!(fixture.is_open(cx));
    fixture.press(cx, "d");
    fixture.press(cx, "p");
    fixture.press(cx, "enter");
    assert!(fixture.is_open(cx));
    assert_eq!(report(&fixture.demo), before);
}

#[gpui_kit::test]
fn escape_and_cancel_close_the_plan_without_running_it(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let before = report(&fixture.demo);
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "d");
    fixture.press(cx, "escape");
    assert!(!fixture.is_open(cx));
    fixture.plan_from(cx, "Report skeleton");
    assert_eq!(fixture.actions(cx)[0], RebaseAction::Pick);
    fixture.click(cx, "plan-cancel");
    assert!(!fixture.is_open(cx));
    fixture.reload(cx);
    assert_eq!(report(&fixture.demo), before);
}

#[gpui_kit::test]
fn a_plan_takes_the_place_of_an_open_file(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let row = fixture.row_of(cx, "Report polish");
    fixture.click(cx, ("commit-row", row));
    fixture.click(cx, ("detail-file", 0usize));
    assert!(fixture.label(cx, "diff-view").is_some());
    // From the command palette, which is there over a file too.
    let base = CommitId::new(git(&fixture.demo, &["rev-parse", "HEAD~2"]));
    cx.update_window(fixture.handle, |_, window, cx| {
        let view = fixture.view.clone();
        view.update(cx, |view, cx| view.open_plan(base, window, cx));
    })
    .unwrap();
    assert_eq!(fixture.label(cx, "diff-view"), None);
    assert!(fixture.label(cx, "plan").is_some());
}

#[gpui_kit::test]
fn a_file_opened_from_the_plan_leaves_it_as_it_was(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "d");
    fixture.click(cx, ("detail-file", 0usize));
    assert_eq!(fixture.label(cx, "plan"), None);
    fixture.press(cx, "escape");
    assert!(fixture.label(cx, "plan").is_some());
    // The keyboard is back in the plan too.
    fixture.press(cx, "down");
    fixture.press(cx, "e");
    let actions = [RebaseAction::Drop, RebaseAction::Edit];
    assert_eq!(fixture.actions(cx)[..2], actions);
}

#[gpui_kit::test]
fn the_plan_takes_the_keyboard_back_with_its_tab(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let view = fixture.view.clone();
        view.update(cx, |view, cx| view.activate(window, cx));
    })
    .unwrap();
    fixture.press(cx, "d");
    assert_eq!(fixture.actions(cx)[0], RebaseAction::Drop);
}

#[gpui_kit::test]
fn a_branch_shown_from_the_panel_leaves_the_keyboard_to_the_plan(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.click(cx, "ref:main");
    fixture.press(cx, "d");
    assert_eq!(fixture.actions(cx)[0], RebaseAction::Drop);
}

#[gpui_kit::test]
fn a_search_does_not_open_under_the_plan(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "secondary-f");
    // The keys still go to the plan.
    fixture.press(cx, "d");
    assert_eq!(fixture.actions(cx)[0], RebaseAction::Drop);
    fixture.press(cx, "escape");
    assert!(!fixture.is_open(cx));
    assert_eq!(fixture.label(cx, "search-bar"), None);
}

#[gpui_kit::test]
fn a_row_dragged_onto_another_takes_its_place(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.drag_to(("plan-row", 3usize), ("plan-row", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(fixture.summaries(cx)[0], "Report totals");
}

#[gpui_kit::test]
fn a_click_chooses_the_row(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.click(cx, ("plan-row", 2usize));
    let selected = cx.update(|cx| fixture.view.read(cx).plan_selection());
    assert_eq!(selected, Some(2));
    fixture.press(cx, "d");
    assert_eq!(fixture.actions(cx)[2], RebaseAction::Drop);
}

impl Fixture {
    /// Replaces the text of the message box shown under `label`.
    fn write_message(&self, cx: &mut TestAppContext, label: &str, text: &str) {
        self.choose(cx, label);
        cx.update_window(self.handle, |_, window, cx| {
            window.press("secondary-a", cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn message(&self, rev: &str) -> String {
        git(&self.demo, &["log", "-1", "--format=%B", rev])
            .trim_end()
            .to_owned()
    }
}

#[gpui_kit::test]
fn a_squash_joins_the_row_below_with_the_message_written(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "down");
    fixture.press(cx, "s");
    assert_eq!(
        fixture.label(cx, "plan-summary").as_deref(),
        Some("4 commits → 3 · 1 joined")
    );
    assert!(fixture.has(cx, "Message of the joined commit"));
    // Letters typed in the box stay in it.
    fixture.write_message(
        cx,
        "Message of the joined commit",
        "Filters and export\n\nboth",
    );
    assert_eq!(fixture.actions(cx)[0], RebaseAction::Pick);
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(
        fixture.log(),
        [
            "Report polish",
            "Filters and export",
            "Report totals",
            "Report skeleton"
        ]
    );
    assert_eq!(fixture.message("HEAD~1"), "Filters and export\n\nboth");
}

#[gpui_kit::test]
fn a_fixup_keeps_the_message_below(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "f");
    assert!(!fixture.has(cx, "Message of the joined commit"));
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(fixture.log()[0], "Report export button");
    assert_eq!(fixture.log().len(), 4);
}

#[gpui_kit::test]
fn a_reword_starts_once_the_message_changes(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "r");
    assert!(fixture.has(cx, "New message"));
    fixture.click(cx, "plan-start");
    assert!(fixture.is_open(cx));
    fixture.write_message(cx, "New message", "Polish the report");
    assert_eq!(
        fixture.label(cx, "plan-summary").as_deref(),
        Some("4 commits → 4 · 1 message changed")
    );
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(fixture.message("HEAD"), "Polish the report");
}

#[gpui_kit::test]
fn a_squash_with_nothing_under_it_cannot_start(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let before = report(&fixture.demo);
    fixture.plan_from(cx, "Report skeleton");
    fixture.click(cx, ("plan-row", 3usize));
    fixture.press(cx, "s");
    assert!(fixture.label(cx, ("plan-alone", 3usize)).is_some());
    fixture.click(cx, "plan-start");
    assert!(fixture.is_open(cx));
    assert_eq!(report(&fixture.demo), before);
}

#[gpui_kit::test]
fn the_commit_menu_opens_the_plan_already_set(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    // Room for the first commit, on the last row.
    resize(cx, fixture.handle, 1200., 1000.);
    fixture.open_menu(cx, "Report filters");
    fixture.choose(cx, "Squash into the Commit Before");
    assert_eq!(fixture.summaries(cx).len(), 4);
    assert_eq!(fixture.actions(cx)[2], RebaseAction::Squash);
    let selected = cx.update(|cx| fixture.view.read(cx).plan_selection());
    assert_eq!(selected, Some(2));
    fixture.press(cx, "escape");

    fixture.open_menu(cx, "Report polish");
    fixture.choose(cx, "Drop This Commit…");
    assert_eq!(fixture.actions(cx), [RebaseAction::Drop]);
    fixture.press(cx, "escape");

    fixture.open_menu(cx, "Initial commit");
    assert!(fixture.has(
        cx,
        "Squash into the Commit Before — Nothing comes before this commit."
    ));
}

#[gpui_kit::test]
fn an_edit_stops_and_continue_adds_the_staged_files(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "down");
    fixture.press(cx, "e");
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    let sha = git(&fixture.demo, &["rev-parse", "--short=7", "HEAD"]);
    assert_eq!(
        fixture.label(cx, "operation-text"),
        Some(format!(
            "Rebase stopped to edit {sha} Report export button (commit 3 of 4)"
        ))
    );
    assert!(fixture.label(cx, "operation-note").is_some());
    assert!(fixture.label(cx, "operation-skip").is_none());

    std::fs::write(fixture.demo.join("extra.txt"), "extra\n").unwrap();
    git(&fixture.demo, &["add", "extra.txt"]);
    fixture.reload(cx);
    fixture.click(cx, "operation-continue");
    fixture.reload(cx);
    assert!(fixture.label(cx, "operation").is_none());
    let files = git(
        &fixture.demo,
        &["show", "--format=", "--name-only", "HEAD~1"],
    );
    assert!(files.lines().any(|f| f == "extra.txt"), "{files}");
    assert_eq!(fixture.log()[1], "Report export button");
}

#[gpui_kit::test]
fn an_edit_stop_started_in_a_terminal_shows_the_same_banner(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let output = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(["rebase", "-i", "HEAD~2"])
        // sed -i differs between macOS and Linux.
        .env(
            "GIT_SEQUENCE_EDITOR",
            "perl -pi -e 's/^pick/edit/ if $. == 1'",
        )
        .output()
        .unwrap();
    assert!(output.status.success());
    fixture.reload(cx);
    let text = fixture.label(cx, "operation-text").unwrap_or_default();
    assert!(text.starts_with("Rebase stopped to edit"), "{text}");
}

fn is_ancestor(demo: &Path, older: &str, newer: &str) -> bool {
    std::process::Command::new("git")
        .current_dir(demo)
        .args(["merge-base", "--is-ancestor", older, newer])
        .status()
        .unwrap()
        .success()
}

#[gpui_kit::test]
fn a_branch_menu_rebases_the_current_branch_onto_it(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.ref_menu(cx, "main");
    fixture.choose(cx, "Rebase feature/report onto main…");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Rebase feature/report onto main")
    );
    fixture.click(cx, "prompt-confirm");
    fixture.reload(cx);
    assert!(is_ancestor(&fixture.demo, "main", "HEAD"));
    assert_eq!(fixture.log().len(), 5);
}

#[gpui_kit::test]
fn an_interactive_rebase_onto_a_branch_opens_the_plan(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    fixture.ref_menu(cx, "main");
    fixture.choose(cx, "Interactive Rebase of feature/report onto main…");
    assert_eq!(
        fixture.label(cx, "plan-title").as_deref(),
        Some("Interactive rebase of feature/report onto main")
    );
    assert_eq!(fixture.summaries(cx).len(), 5);
    // Replaying onto another branch starts even with nothing changed.
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert!(!fixture.is_open(cx));
    assert!(is_ancestor(&fixture.demo, "main", "HEAD"));
    assert_eq!(fixture.log().len(), 5);
}

#[gpui_kit::test]
fn a_branch_already_contained_is_greyed(cx: &mut TestAppContext) {
    let fixture = open(cx, "main");
    git(&fixture.demo, &["branch", "old", "main~2"]);
    fixture.reload(cx);
    fixture.ref_menu(cx, "old");
    assert!(fixture.has(
        cx,
        "Rebase main onto old… — main already has every commit of old."
    ));
}

#[gpui_kit::test]
fn the_plan_warns_about_pushed_commits(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/export");
    git(
        &fixture.demo,
        &["branch", "-q", "-u", "origin/feature/export"],
    );
    fixture.reload(cx);
    fixture.open_menu(cx, "Merge branch 'feature/login'");
    fixture.choose(cx, "Interactive rebase of feature/export from here…");
    let warning = fixture.label(cx, "plan-pushed").unwrap_or_default();
    assert!(
        warning.starts_with("2 of these commits are already on origin/feature/export"),
        "{warning}"
    );
}

#[gpui_kit::test]
fn other_branches_on_the_commits_can_move_with_them(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    git(&fixture.demo, &["branch", "report-wip", "HEAD~2"]);
    fixture.reload(cx);
    fixture.ref_menu(cx, "main");
    fixture.choose(cx, "Interactive Rebase of feature/report onto main…");
    assert_eq!(
        fixture.label(cx, "plan-move-branches").as_deref(),
        Some("☐ Also move the branches on these commits: report-wip")
    );
    fixture.click(cx, "plan-move-branches");
    assert!(
        fixture
            .label(cx, "plan-move-branches")
            .unwrap_or_default()
            .starts_with("☑")
    );
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert!(is_ancestor(&fixture.demo, "main", "report-wip"));
    let wip = git(&fixture.demo, &["log", "-1", "--format=%s", "report-wip"]);
    assert_eq!(wip.trim(), "Report filters");
}

#[gpui_kit::test]
fn a_rebase_refused_for_changed_files_runs_again_stashed(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    fixture.reload(cx);
    fixture.plan_from(cx, "Report skeleton");
    fixture.press(cx, "d");
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(fixture.log().len(), 5);
    fixture.click(cx, ("notification-stash-pull", 0usize));
    fixture.reload(cx);
    assert_eq!(fixture.log().len(), 4);
    let content = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(content, "changed\n");
}

#[gpui_kit::test]
fn the_end_says_what_came_out_and_undo_brings_it_all_back(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/report");
    let before = git(&fixture.demo, &["rev-parse", "HEAD"]);
    git(&fixture.demo, &["branch", "report-wip", "HEAD~1"]);
    let wip = git(&fixture.demo, &["rev-parse", "report-wip"]);
    fixture.reload(cx);
    fixture.plan_from(cx, "Report skeleton");
    // The filters join the totals: the commits above get new ids.
    fixture.click(cx, ("plan-row", 2usize));
    fixture.press(cx, "s");
    fixture.click(cx, "plan-move-branches");
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(
        fixture.label(cx, ("notification-title", 0usize)).as_deref(),
        Some("Rebase done")
    );
    assert_eq!(
        fixture.label(cx, ("notification-text", 0usize)).as_deref(),
        Some("4 commits → 3 on feature/report")
    );
    assert!(
        fixture
            .label(cx, ("notification-force-push", 0usize))
            .is_none()
    );
    assert_ne!(git(&fixture.demo, &["rev-parse", "report-wip"]), wip);
    fixture.click(cx, ("notification-undo", 0usize));
    fixture.reload(cx);
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), before);
    assert_eq!(git(&fixture.demo, &["rev-parse", "report-wip"]), wip);
    assert_eq!(
        fixture.label(cx, ("notification-title", 1usize)).as_deref(),
        Some("Rebase undone")
    );
}

#[gpui_kit::test]
fn a_rebase_of_pushed_commits_offers_a_force_push(cx: &mut TestAppContext) {
    let fixture = open(cx, "feature/export");
    git(
        &fixture.demo,
        &["branch", "-q", "-u", "origin/feature/export"],
    );
    fixture.reload(cx);
    fixture.open_menu(cx, "Merge branch 'feature/login'");
    fixture.choose(cx, "Interactive rebase of feature/export from here…");
    fixture.press(cx, "d");
    fixture.click(cx, "plan-start");
    fixture.reload(cx);
    assert_eq!(
        fixture.label(cx, ("notification-title", 0usize)).as_deref(),
        Some("Rebase done")
    );
    fixture.click(cx, ("notification-force-push", 0usize));
    let title = fixture.label(cx, "prompt-title").unwrap_or_default();
    assert!(title.contains("origin/feature/export"), "{title}");
}

/// Three more commits on `feature/report`: two that follow each other in a file, and one apart.
fn with_prices(cx: &mut TestAppContext) -> Fixture {
    let fixture = open(cx, "feature/report");
    for (file, text) in [
        ("price.txt", "one"),
        ("price.txt", "two"),
        ("apart.txt", "x"),
    ] {
        std::fs::write(fixture.demo.join(file), format!("{text}\n")).unwrap();
        git(&fixture.demo, &["add", "-A"]);
        git(
            &fixture.demo,
            &["commit", "-q", "-m", &format!("Price {text}")],
        );
    }
    fixture.reload(cx);
    fixture.plan_from(cx, "Report polish");
    fixture
}

impl Fixture {
    /// Lets the plan rest, for git to try it out.
    fn rest(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }

    fn forecast(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, "plan-forecast").expect("a forecast")
    }

    fn after(&self, cx: &mut TestAppContext) -> Vec<String> {
        let rows = (0..).map_while(|row| self.label(cx, ("plan-after", row as usize)));
        rows.collect()
    }
}

#[gpui_kit::test]
fn the_plan_says_where_the_rebase_would_stop(cx: &mut TestAppContext) {
    let fixture = with_prices(cx);
    let clean = "This plan applies without a conflict.";
    assert_eq!(fixture.forecast(cx), clean);
    // "Price two" goes under "Price one", which it follows.
    fixture.press(cx, "down");
    fixture.press(cx, "alt-down");
    assert_eq!(fixture.forecast(cx), "Looking for conflicts…");
    fixture.rest(cx);
    assert_eq!(
        fixture.forecast(cx),
        "The rebase will stop at “Price two”: conflict in price.txt. \
         You can resolve it, skip this commit or abort."
    );
    let mark = |cx: &mut TestAppContext, row: usize| fixture.label(cx, ("plan-conflict", row));
    assert_eq!(mark(cx, 0), None);
    assert_eq!(mark(cx, 1).as_deref(), Some("maybe a conflict"));
    assert_eq!(mark(cx, 2).as_deref(), Some("Conflict · price.txt"));
    // The commit that was in the way goes, then the one that depends on it.
    fixture.press(cx, "d");
    fixture.rest(cx);
    assert_eq!(fixture.forecast(cx), clean);
    assert_eq!(mark(cx, 2), None);
    assert!(git(&fixture.demo, &["status", "--porcelain"]).is_empty());
}

#[gpui_kit::test]
fn the_commits_left_show_when_there_is_room(cx: &mut TestAppContext) {
    let fixture = with_prices(cx);
    resize(cx, fixture.handle, 1600., 900.);
    fixture.label(cx, "plan");
    cx.run_until_parked();
    assert_eq!(fixture.after(cx), ["Price x", "Price two", "Price one"]);
    fixture.press(cx, "d");
    fixture.press(cx, "down");
    fixture.press(cx, "f");
    assert_eq!(fixture.after(cx), ["Price one, with “Price two”"]);
    resize(cx, fixture.handle, 1000., 900.);
    fixture.label(cx, "plan");
    cx.run_until_parked();
    assert!(fixture.after(cx).is_empty());
}
