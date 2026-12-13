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
