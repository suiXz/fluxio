//! The template of commit messages: its window, and the form it fills.

mod common;

use std::path::PathBuf;

use common::{git, open_demo, with_git};
use fluxio_app::settings::Draft;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

const TEXT: &str = "type: subject\n\n# Why this change?\n\nRefs:\n";

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&std::path::Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

fn with_template(demo: &std::path::Path) {
    std::fs::write(demo.join(".git/template.txt"), TEXT).unwrap();
    git(demo, &["config", "commit.template", ".git/template.txt"]);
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

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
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

    fn open_window(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.ask_template(window, cx));
            window.render_frame(cx);
        })
        .unwrap();
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn draft(&self, cx: &mut TestAppContext) -> Draft {
        self.label(cx, "toolbar");
        cx.update(|cx| self.view.read(cx).commit_draft(cx))
    }

    fn setting(&self) -> String {
        let args = [
            "config",
            "--local",
            "--default",
            "",
            "--get",
            "commit.template",
        ];
        git(&self.demo, &args)
    }
}

#[gpui_kit::test]
fn the_form_opens_with_the_template_and_leaves_its_guides_out(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        with_template(demo);
        std::fs::write(demo.join("new.txt"), "new\n").unwrap();
        git(demo, &["add", "new.txt"]);
    });
    let draft = fixture.draft(cx);
    assert_eq!(draft.title, "type: subject");
    assert_eq!(draft.body, "# Why this change?\n\nRefs:");
    let before = git(&fixture.demo, &["rev-parse", "HEAD"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.commit(cx)));
    cx.run_until_parked();
    // The title is still the one to replace.
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), before);
    fixture.click(cx, "working-row");
    fixture.click(cx, "commit-title");
    fixture.type_text(cx, "!");
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.commit(cx)));
    cx.run_until_parked();
    fixture.reload(cx);
    let message = git(&fixture.demo, &["log", "-1", "--format=%B"]);
    assert!(message.contains('!'), "{message}");
    assert!(message.trim().ends_with("\n\nRefs:"), "{message}");
    assert!(!message.contains("# Why"), "{message}");
    // Ready for the next one.
    assert_eq!(fixture.draft(cx).title, "type: subject");
}

#[gpui_kit::test]
fn a_message_already_begun_is_kept(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    });
    fixture.click(cx, "working-row");
    fixture.click(cx, "commit-title");
    fixture.type_text(cx, "Mine");
    with_template(&fixture.demo);
    fixture.reload(cx);
    assert_eq!(fixture.draft(cx).title, "Mine");
}

#[gpui_kit::test]
fn a_template_is_written_for_this_repository(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_window(cx);
    assert_eq!(
        fixture.label(cx, "template-note").as_deref(),
        Some(
            "Written in .gitmessage, at the root of the repository. You can share it with a commit."
        )
    );
    // Nothing to save yet.
    fixture.click(cx, "prompt-confirm");
    assert!(!fixture.demo.join(".gitmessage").exists());
    fixture.open_window(cx);
    fixture.type_text(cx, "kind: what");
    fixture.click(cx, "prompt-confirm");
    let file = fixture.demo.join(".gitmessage");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kind: what\n");
    assert_eq!(fixture.setting(), ".gitmessage");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Template saved"));
    assert_eq!(fixture.draft(cx).title, "kind: what");
    // Removed, the file stays, and the form is empty again.
    fixture.open_window(cx);
    fixture.click(cx, "template-remove");
    assert_eq!(fixture.setting(), "");
    assert!(file.exists());
    assert_eq!(fixture.draft(cx), Draft::default());
}

#[gpui_kit::test]
fn the_template_that_a_repository_brings_is_offered(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        std::fs::write(demo.join(".gitmessage"), TEXT).unwrap();
    });
    // Never used without being asked.
    assert_eq!(fixture.draft(cx), Draft::default());
    fixture.open_window(cx);
    let label = fixture.label(cx, "prompt-confirm");
    assert_eq!(label.as_deref(), Some("Use"));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.setting(), ".gitmessage");
    assert_eq!(fixture.draft(cx).title, "type: subject");
}
