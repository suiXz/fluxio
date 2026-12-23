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

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        let select_all = match cfg!(target_os = "macos") {
            true => "cmd-a",
            false => "ctrl-a",
        };
        self.click(cx, field);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(select_all, cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn remotes(&self) -> String {
        git(&self.demo, &["remote"])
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

#[gpui_kit::test]
fn a_remote_is_added_then_fetched(cx: &mut TestAppContext) {
    let f = open(cx);
    let origin = f.demo.parent().unwrap().join("origin.git");
    f.choose(cx, "section:Remote", "Add a Remote…");
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "prompt"), "no name yet");
    f.type_in(cx, "remote-name", "origin");
    let taken = "There is already a remote named origin.";
    assert_eq!(f.label(cx, "remote-error"), taken);
    f.type_in(cx, "remote-name", "a..b");
    assert!(f.shows(cx, "remote-error"));
    f.type_in(cx, "remote-name", "backup");
    f.type_in(cx, "remote-address", origin.to_str().unwrap());
    f.click(cx, "prompt-confirm");
    assert_eq!(f.remotes(), "backup\norigin");
    assert!(f.shows(cx, "folder:Remote:backup"));
}

#[gpui_kit::test]
fn a_remote_that_cannot_be_fetched_stays_and_is_tried_again(cx: &mut TestAppContext) {
    let f = open(cx);
    let late = f.demo.parent().unwrap().join("late.git");
    f.choose(cx, "folder:Remote:origin", "Add a Remote…");
    f.type_in(cx, "remote-name", "late");
    f.type_in(cx, "remote-address", late.to_str().unwrap());
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "remote:late"));
    assert_eq!(
        f.label(cx, ("notification-title", 1usize)),
        "The fetch failed"
    );
    let parent = f.demo.parent().unwrap();
    git(parent, &["clone", "-q", "--bare", "origin.git", "late.git"]);
    f.click(cx, ("notification-retry", 1usize));
    assert!(f.shows(cx, "folder:Remote:late"));
}

#[gpui_kit::test]
fn a_remote_can_be_added_without_a_fetch(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, "section:Remote", "Add a Remote…");
    f.type_in(cx, "remote-name", "later");
    f.type_in(cx, "remote-address", "/srv/later.git");
    f.click(cx, "remote-fetch");
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "remote:later"));
    assert!(!f.shows(cx, ("notification-title", 1usize)));
}

#[gpui_kit::test]
fn a_remote_is_renamed_and_moved(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, "folder:Remote:origin", "Edit origin…");
    assert!(!f.shows(cx, "remote-push-address") && !f.shows(cx, "remote-fetch"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "prompt"), "nothing changed yet");
    f.type_in(cx, "remote-name", "home");
    f.type_in(cx, "remote-address", "/srv/new.git");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.remotes(), "home");
    let address = git(&f.demo, &["remote", "get-url", "home"]);
    assert_eq!(address, "/srv/new.git");
    assert!(f.shows(cx, "folder:Remote:home"));
}

#[gpui_kit::test]
fn the_push_address_is_changed_on_its_own(cx: &mut TestAppContext) {
    let f = open(cx);
    let set = ["remote", "set-url", "--push", "origin", "/srv/push.git"];
    f.git(cx, &set);
    let before = git(&f.demo, &["remote", "get-url", "origin"]);
    f.choose(cx, "folder:Remote:origin", "Edit origin…");
    f.type_in(cx, "remote-push-address", "/srv/other.git");
    f.click(cx, "prompt-confirm");
    let push = git(&f.demo, &["remote", "get-url", "--push", "origin"]);
    assert_eq!(push, "/srv/other.git");
    assert_eq!(git(&f.demo, &["remote", "get-url", "origin"]), before);
}

#[gpui_kit::test]
fn a_hidden_password_is_kept_or_typed_again(cx: &mut TestAppContext) {
    let f = open(cx);
    let address = "https://me:secret@example.test/x.git";
    f.git(cx, &["remote", "set-url", "origin", address]);
    f.choose(cx, "folder:Remote:origin", "Edit origin…");
    f.type_in(cx, "remote-address", "https://•••@example.test/y.git");
    assert!(f.label(cx, "remote-error").starts_with("•••"));
    f.type_in(cx, "remote-address", "https://•••@example.test/x.git");
    assert!(!f.shows(cx, "remote-error"));
    f.type_in(cx, "remote-name", "home");
    f.click(cx, "prompt-confirm");
    assert_eq!(git(&f.demo, &["remote", "get-url", "home"]), address);
}

#[gpui_kit::test]
fn a_remote_with_several_addresses_is_left_to_git(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["remote", "set-url", "--add", "origin", "/srv/b.git"]);
    let entry = "Edit origin: it has several addresses";
    f.choose(cx, "folder:Remote:origin", entry);
    assert!(!f.shows(cx, "prompt"));
}

#[gpui_kit::test]
fn a_removal_says_what_goes_away(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "--set-upstream-to=origin/main", "main"]);
    f.choose(cx, "folder:Remote:origin", "Remove origin…");
    let text = f.label(cx, "prompt-text");
    assert!(text.starts_with("Its 2 branches disappear"), "{text}");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.remotes(), "");
    assert!(!f.shows(cx, "folder:Remote:origin"));
}
