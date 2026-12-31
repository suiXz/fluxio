mod common;

use std::path::PathBuf;

use common::{choose_in_menu, git, open_demo, with_git, with_plain_shell};
use fluxio_app::model::git_journal::ActionEnd;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    cx.update(with_plain_shell);
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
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

    fn fetch(&self, cx: &mut TestAppContext) {
        choose_in_menu(cx, self.handle, "pull-menu", "Fetch All Remotes");
    }

    fn fail_a_fetch(&self, cx: &mut TestAppContext) {
        let gone = ["remote", "set-url", "origin", "/gone/origin.git"];
        git(&self.demo, &gone);
        self.fetch(cx);
    }

    fn open_journal(&self, cx: &mut TestAppContext) {
        self.view.update(cx, |view, cx| view.toggle_journal(cx));
    }

    fn copied(&self, cx: &mut TestAppContext) -> String {
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        copied.unwrap_or_default()
    }
}

#[gpui_kit::test]
fn each_action_is_a_line_that_opens_on_what_git_said(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.open_journal(cx);
    let empty = fixture.label(cx, "journal-empty").unwrap();
    assert!(empty.starts_with("No git command yet"), "{empty}");
    fixture.fetch(cx);
    let line = fixture.label(cx, ("journal-entry", 0usize)).unwrap();
    assert!(line.starts_with("Fetch, done, git fetch --all"), "{line}");

    assert_eq!(fixture.label(cx, "journal-answer-0-0"), None);
    fixture.click(cx, ("journal-entry", 0usize));
    assert!(fixture.label(cx, "journal-answer-0-0").is_some());
    fixture.click(cx, ("journal-copy", 0usize));
    assert!(fixture.copied(cx).starts_with("git fetch --all"));
    fixture.click(cx, ("journal-copy-all", 0usize));
    let copied = fixture.copied(cx);
    assert!(copied.contains("(exit code 0, "), "{copied}");
    fixture.click(cx, ("journal-entry", 0usize));
    assert_eq!(fixture.label(cx, "journal-answer-0-0"), None);
}

#[gpui_kit::test]
fn a_failure_leads_to_its_commands(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.fetch(cx);
    fixture.fail_a_fetch(cx);
    assert!(
        !fixture
            .view
            .read_with(cx, |view, _| view.is_journal_shown())
    );
    // The first message is the one of the fetch that went well.
    fixture.click(cx, ("notification-journal", 1usize));
    assert!(
        fixture
            .view
            .read_with(cx, |view, _| view.is_journal_shown())
    );
    let said = fixture.label(cx, "journal-answer-1-0").unwrap();
    assert!(said.contains("/gone/origin.git"), "{said}");
}

#[gpui_kit::test]
fn the_failures_are_seen_alone(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.open_journal(cx);
    fixture.click(cx, "journal-failures");
    assert_eq!(
        fixture.label(cx, "journal-empty").as_deref(),
        Some("No failure.")
    );
    fixture.fetch(cx);
    assert!(fixture.label(cx, "journal-empty").is_some());
    fixture.fail_a_fetch(cx);
    assert_eq!(
        fixture.label(cx, "journal-failures").as_deref(),
        Some("Failures (1)")
    );
    assert_eq!(fixture.label(cx, ("journal-entry", 0usize)), None);
    assert!(fixture.label(cx, ("journal-entry", 1usize)).is_some());
    fixture.click(cx, "journal-all");
    assert!(fixture.label(cx, ("journal-entry", 0usize)).is_some());
    let ends = fixture.view.read_with(cx, |view, _| {
        let entries = view.journal().shown(false);
        entries.map(|entry| entry.end).collect::<Vec<_>>()
    });
    assert_eq!(ends, [ActionEnd::Failed, ActionEnd::Done]);
}

#[gpui_kit::test]
fn the_journal_and_the_terminals_share_the_panel(cx: &mut TestAppContext) {
    let fixture = open(cx);
    // No shell starts for the journal.
    fixture.open_journal(cx);
    assert_eq!(fixture.label(cx, ("terminal-tab", 0usize)), None);
    fixture.click(cx, "terminal-toggle");
    assert!(fixture.label(cx, ("terminal-tab", 0usize)).is_some());
    assert!(
        !fixture
            .view
            .read_with(cx, |view, _| view.is_journal_shown())
    );
    fixture.click(cx, "journal-tab");
    assert!(
        fixture
            .view
            .read_with(cx, |view, _| view.is_journal_shown())
    );
    assert!(
        fixture
            .view
            .read_with(cx, |view, _| view.shown_terminal().is_none())
    );
    fixture.click(cx, ("terminal-tab", 0usize));
    assert!(
        fixture
            .view
            .read_with(cx, |view, _| view.shown_terminal().is_some())
    );
    fixture.click(cx, "journal-tab");
    fixture.click(cx, "terminal-close");
    assert_eq!(fixture.label(cx, "terminal-panel"), None);
}

#[gpui_kit::test]
fn a_branch_gone_from_the_server_leaves_the_list_and_the_journal_says_where_it_was(
    cx: &mut TestAppContext,
) {
    let fixture = open(cx);
    let origin = git(&fixture.demo, &["remote", "get-url", "origin"]);
    let origin = PathBuf::from(origin.trim());
    git(&origin, &["branch", "leaving", "main"]);
    fixture.fetch(cx);
    let knows = |cx: &mut TestAppContext| {
        fixture.view.read_with(cx, |view, _| {
            let refs = &view.snapshot().unwrap().refs;
            refs.iter().any(|r| r.name == "origin/leaving")
        })
    };
    assert!(knows(cx));
    let commit = git(&origin, &["rev-parse", "main"]);
    git(&origin, &["branch", "-D", "leaving"]);
    fixture.fetch(cx);
    assert!(!knows(cx));

    fixture.open_journal(cx);
    fixture.click(cx, ("journal-entry", 1usize));
    let gone = format!("origin/leaving was on commit {}", &commit[..7]);
    let line = fixture.label(cx, "journal-gone-1-0-0");
    assert_eq!(line.as_deref(), Some(gone.as_str()));
    fixture.click(cx, ("journal-copy-all", 1usize));
    assert!(fixture.copied(cx).contains(&gone));
}
