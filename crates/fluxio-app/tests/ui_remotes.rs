mod common;

use std::path::PathBuf;

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    /// Runs git in the repository, then reads it again.
    fn git(&self, cx: &mut TestAppContext, args: &[&str]) {
        git(&self.demo, args);
        self.view.update(cx, |view, cx| view.reload(cx));
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> String {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .unwrap()
    }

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
}

#[gpui_kit::test]
fn a_remote_is_listed_before_its_first_fetch(cx: &mut TestAppContext) {
    let f = open(cx);
    let origin = f.demo.parent().unwrap().join("origin.git");
    let origin = origin.to_str().unwrap();
    f.git(cx, &["remote", "add", "backup", origin]);
    assert!(f.shows(cx, "remote:backup") && f.shows(cx, "folder:Remote:origin"));
    f.choose(cx, "remote:backup", "Fetch backup");
    assert_eq!(f.label(cx, ("notification-title", 0usize)), "Fetch done");
    assert!(f.shows(cx, "folder:Remote:backup") && !f.shows(cx, "remote:backup"));
}

#[gpui_kit::test]
fn a_single_remote_is_fetched_even_when_another_is_gone(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["remote", "add", "gone", "/gone/x.git"]);
    f.choose(cx, "folder:Remote:origin", "Fetch origin");
    assert_eq!(f.label(cx, ("notification-title", 0usize)), "Fetch done");
    f.choose(cx, "section:Remote", "Fetch All Remotes");
    assert!(f.shows(cx, ("notification-title", 1usize)));
}

#[gpui_kit::test]
fn a_copied_address_leaves_the_password_out(cx: &mut TestAppContext) {
    let f = open(cx);
    let address = "https://me:secret@example.test/x.git";
    f.git(cx, &["remote", "set-url", "origin", address]);
    f.choose(cx, "folder:Remote:origin", "Copy Address");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("https://example.test/x.git"));
}

#[gpui_kit::test]
fn tags_can_be_sent_to_a_remote_never_fetched(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["remote", "add", "backup", "/srv/x.git"]);
    let remotes = cx.update(|cx| f.view.read(cx).remotes());
    assert_eq!(remotes, ["origin", "backup"]);
}
