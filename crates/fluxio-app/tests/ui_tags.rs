mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, open_demo};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    origin: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Opens the demo repository with the git of this computer, and a name for annotated tags.
fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(|_| GitPrograms {
                programs: vec![GitProgram {
                    path: "git".into(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    Fixture {
        origin: demo.parent().unwrap().join("origin.git"),
        _dir: dir,
        demo,
        handle,
        view,
    }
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

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(keys, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// Types a name in the open window, over the one that is there.
    fn type_name(&self, cx: &mut TestAppContext, name: &str) {
        let select_all = match cfg!(target_os = "macos") {
            true => "cmd-a",
            false => "ctrl-a",
        };
        self.press(cx, select_all);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(name, cx);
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

    fn row_of(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let commits = &self.view.read(cx).snapshot().unwrap().commits;
            commits.iter().position(|c| c.summary == summary).unwrap()
        })
    }

    fn tag_of(&self, name: &str) -> (String, String) {
        let kind = git(&self.demo, &["cat-file", "-t", name]);
        let summary = git(&self.demo, &["log", "-1", "--format=%s", name]);
        (kind, summary)
    }
}

#[gpui_kit::test]
fn an_annotated_tag_is_created_on_a_commit_with_its_name_as_message(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let row = fixture.row_of(cx, "Add config");
    fixture.choose(cx, ("commit-row", row), "Create a Tag Here…");
    assert!(fixture.label(cx, "tag-annotated").unwrap().starts_with('◉'));
    fixture.type_name(cx, "v0.2");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(fixture.tag_of("v0.2"), ("tag".into(), "Add config".into()));
    let message = git(
        &fixture.demo,
        &["tag", "-l", "--format=%(contents)", "v0.2"],
    );
    assert_eq!(message.trim(), "v0.2");
}

#[gpui_kit::test]
fn a_lightweight_tag_has_no_message(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:gh-pages", "Create a Tag Here…");
    fixture.click(cx, "tag-lightweight");
    assert!(fixture.label(cx, "tag-lightweight-hint").is_some());
    fixture.type_name(cx, "pages-mark");
    fixture.press(cx, "enter");
    let (kind, _) = fixture.tag_of("pages-mark");
    assert_eq!(kind, "commit");
}

#[gpui_kit::test]
fn a_taken_or_invalid_name_is_refused_before_git_runs(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, ("commit-row", 2usize), "Create a Tag Here…");
    for (name, error) in [
        ("two words", "Git does not accept this name."),
        ("v1.0", "There is already a tag named v1.0."),
    ] {
        fixture.type_name(cx, name);
        assert_eq!(fixture.label(cx, "tag-name-error").as_deref(), Some(error));
        fixture.press(cx, "enter");
        assert!(fixture.label(cx, "prompt").is_some());
    }
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, "prompt"), None);
}

#[gpui_kit::test]
fn the_next_version_is_proposed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let proposed = |summary: &str, cx: &mut TestAppContext| {
        let row = fixture.row_of(cx, summary);
        cx.update(|cx| {
            let view = fixture.view.read(cx);
            let at = view.snapshot().unwrap().commits[row].id.clone();
            view.proposed_tag_name(&at)
        })
    };
    assert_eq!(
        proposed("Local work not pushed", cx).as_deref(),
        Some("v1.1")
    );
    assert_eq!(proposed("Fix typo in README", cx).as_deref(), Some("v0.2"));
    assert_eq!(proposed("Initial commit", cx), None);
}

#[gpui_kit::test]
fn the_tag_section_creates_on_head_and_the_push_box_is_remembered(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "section:Tags", "Create a Tag on HEAD…");
    assert_eq!(
        fixture.label(cx, "tag-push").as_deref(),
        Some("☐ Push to origin")
    );
    fixture.click(cx, "tag-push");
    fixture.type_name(cx, "v1.1");
    fixture.click(cx, "prompt-confirm");
    let (_, summary) = fixture.tag_of("v1.1");
    assert_eq!(summary, "Local work not pushed");
    let remote = git(&fixture.origin, &["tag", "--list", "v1.1"]);
    assert_eq!(remote, "v1.1");

    fixture.choose(cx, "section:Tags", "Create a Tag on HEAD…");
    assert_eq!(
        fixture.label(cx, "tag-push").as_deref(),
        Some("☑ Push to origin")
    );
}

impl Fixture {
    /// Titles and texts of the notifications shown, newest last.
    fn notifications(&self, cx: &mut TestAppContext) -> Vec<(String, String)> {
        (0..8usize)
            .filter_map(|i| {
                let title = self.label(cx, ("notification-title", i))?;
                let text = self.label(cx, ("notification-text", i)).unwrap_or_default();
                Some((title, text))
            })
            .collect()
    }
}

#[gpui_kit::test]
fn a_tag_is_pushed_from_its_menu_and_says_so(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v1.0", "Push v1.0 to origin");
    assert_eq!(git(&fixture.origin, &["tag", "--list", "v1.0"]), "v1.0");
    let shown = fixture.notifications(cx);
    assert!(
        shown.contains(&("Push done".into(), "v1.0 sent to origin.".into())),
        "{shown:?}"
    );
    fixture.choose(cx, "ref:v1.0", "Push v1.0 to origin");
    let shown = fixture.notifications(cx);
    assert!(
        shown.contains(&("Nothing to push".into(), "origin already has v1.0.".into())),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn every_tag_is_pushed_from_the_section(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "section:Tags", "Push All Tags to origin");
    assert_eq!(git(&fixture.origin, &["tag", "--list"]), "v0.1\nv1.0");
    let shown = fixture.notifications(cx);
    assert!(
        shown.contains(&("Push done".into(), "2 tags sent to origin.".into())),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn a_tag_is_checked_out_on_no_branch_after_a_warning(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v1.0", "Checkout v1.0");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Checkout v1.0?")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(git(&fixture.demo, &["branch", "--show-current"]), "");
    let head = git(&fixture.demo, &["rev-parse", "HEAD"]);
    assert_eq!(head, git(&fixture.demo, &["rev-parse", "v1.0^{commit}"]));
}

#[gpui_kit::test]
fn the_tag_label_of_the_graph_has_the_same_menu(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let row = fixture.row_of(cx, "Add config");
    fixture.choose(cx, ("ref-label", row), "Push v0.1 to origin");
    assert_eq!(git(&fixture.origin, &["tag", "--list"]), "v0.1");
}

#[gpui_kit::test]
fn a_tag_the_remote_has_elsewhere_is_refused(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v0.1", "Push v0.1 to origin");
    git(&fixture.demo, &["tag", "--force", "v0.1", "HEAD"]);
    fixture.view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    fixture.choose(cx, "ref:v0.1", "Push v0.1 to origin");
    let shown = fixture.notifications(cx);
    let refused = "The remote already has a tag of that name on another commit. Nothing was sent.";
    assert!(shown.iter().any(|(_, text)| text == refused), "{shown:?}");
}

#[gpui_kit::test]
fn every_remote_is_offered_the_current_one_first(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let parent = fixture.demo.parent().unwrap();
    git(
        parent,
        &["clone", "-q", "--bare", "origin.git", "backup.git"],
    );
    git(&fixture.demo, &["remote", "add", "backup", "../backup.git"]);
    git(&fixture.demo, &["fetch", "-q", "backup"]);
    fixture.view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    let remotes = cx.update(|cx| fixture.view.read(cx).remotes());
    assert_eq!(remotes, ["origin", "backup"]);
}

impl Fixture {
    fn tags(&self) -> String {
        git(&self.demo, &["tag", "--list"])
    }

    fn undo(&self, cx: &mut TestAppContext) {
        self.view.update(cx, |view, cx| view.undo_last(cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_deleted_tag_comes_back_the_same_with_undo(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let object = git(&fixture.demo, &["rev-parse", "v1.0"]);
    fixture.choose(cx, "ref:v1.0", "Delete v1.0…");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Delete v1.0?")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.tags(), "v0.1");
    let shown = fixture.notifications(cx);
    assert!(
        shown.contains(&("Tag deleted".into(), "v1.0".into())),
        "{shown:?}"
    );
    fixture.undo(cx);
    assert_eq!(git(&fixture.demo, &["rev-parse", "v1.0"]), object);
    let shown = fixture.notifications(cx);
    assert!(
        shown.contains(&("Tag put back".into(), "v1.0".into())),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn a_tag_is_deleted_on_the_remote_too_and_undo_says_it_is_back_here_only(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v1.0", "Push v1.0 to origin");
    fixture.choose(cx, "ref:v1.0", "Delete v1.0…");
    fixture.click(cx, "prompt-other");
    assert_eq!(fixture.tags(), "v0.1");
    assert_eq!(git(&fixture.origin, &["tag", "--list"]), "");
    fixture.undo(cx);
    assert_eq!(fixture.tags(), "v0.1\nv1.0");
    let text = "v1.0 is back here only. Push it again to put it back on origin.";
    let shown = fixture.notifications(cx);
    assert!(shown.iter().any(|(_, t)| t == text), "{shown:?}");
}

#[gpui_kit::test]
fn deleting_a_tag_the_remote_does_not_have_is_no_failure(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v0.1", "Delete v0.1…");
    fixture.click(cx, "prompt-other");
    assert_eq!(fixture.tags(), "v1.0");
    let shown = fixture.notifications(cx);
    let absent = (
        "Tag deleted on origin".to_owned(),
        "origin did not have v0.1.".to_owned(),
    );
    assert!(shown.contains(&absent), "{shown:?}");
}

#[gpui_kit::test]
fn another_action_after_the_deletion_ends_its_undo(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.choose(cx, "ref:v0.1", "Delete v0.1…");
    fixture.click(cx, "prompt-confirm");
    fixture.choose(cx, "ref:v1.0", "Push v1.0 to origin");
    fixture.undo(cx);
    assert_eq!(fixture.tags(), "v1.0");
}
