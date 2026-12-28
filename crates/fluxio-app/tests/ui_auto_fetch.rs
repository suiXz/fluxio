//! The fetch that starts by itself.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::{choose_in_menu, git, open_test_window, with_git};
use fluxio_app::model::git_journal::ActionEnd;
use fluxio_app::settings::{AutoFetch, Settings, SettingsDir};
use fluxio_app::ui::ask_card::Asker;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::actions::GitAction;
use fluxio_testkit::{WebServer, make_demo};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext, VisualTestContext};

const TICK: Duration = Duration::from_secs(21);

struct Fixture {
    root: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// A window on the demo repository, with these settings; `prepare` changes the repository first.
fn open(
    cx: &mut TestAppContext,
    settings: impl FnOnce(&mut Settings, &Path),
    prepare: impl FnOnce(&Path),
) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(root.path()));
    prepare(&demo);
    let dir = root.path().join("settings");
    let mut kept = Settings::default();
    settings(&mut kept, &demo);
    kept.save(&dir).unwrap();
    cx.update(|cx| cx.set_global(SettingsDir(dir.clone())));
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(dir, window, cx))
    });
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.update(with_git);
    cx.update(|cx| cx.set_global(Asker(env!("CARGO_BIN_EXE_fluxio").into())));
    let f = Fixture {
        root,
        demo,
        handle,
        workspace,
    };
    f.open_repo(cx, &f.demo);
    cx.run_until_parked();
    f
}

fn every_ten(settings: &mut Settings, _: &Path) {
    settings.auto_fetch = AutoFetch::Ten;
}

impl Fixture {
    fn open_repo(&self, cx: &mut TestAppContext, path: &Path) {
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |w, cx| w.open_recent(path, window, cx));
        })
        .unwrap();
    }

    fn view(&self, cx: &mut TestAppContext) -> Entity<RepoView> {
        cx.update(|cx| self.workspace.read(cx).active_repo().cloned())
            .expect("a repository is shown")
    }

    /// The names and the ends of what the journal has, the newest first.
    fn ran(&self, cx: &mut TestAppContext) -> Vec<(bool, ActionEnd)> {
        self.view(cx).read_with(cx, |view, _| {
            let entries = view.journal().shown(false);
            entries
                .map(|entry| (entry.is_automatic, entry.end))
                .collect()
        })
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
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_and_enter(&self, cx: &mut TestAppContext, text: &str) {
        for key in [None, Some("enter")] {
            cx.update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                match key {
                    Some(key) => window.press(key, cx),
                    None => window.input(text, cx),
                }
            })
            .unwrap();
            cx.run_until_parked();
        }
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.root.path().join("settings"))
    }

    fn tick(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
    }

    /// Changes the settings as another window does.
    fn turn_on(&self) {
        let mut settings = self.settings();
        settings.auto_fetch = AutoFetch::Ten;
        settings.save(&self.root.path().join("settings")).unwrap();
    }
}

/// As if git had fetched this long ago.
fn fetched(demo: &Path, ago: Duration) {
    let path = demo.join(".git/FETCH_HEAD");
    std::fs::write(&path, "somewhere\n").unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - ago).unwrap();
}

fn never_fetched(demo: &Path) {
    let _ = std::fs::remove_file(demo.join(".git/FETCH_HEAD"));
}

fn minutes(count: u64) -> Duration {
    Duration::from_secs(count * 60)
}

/// Makes the server of `demo` have a branch that `demo` does not know.
fn add_branch(demo: &Path, name: &str) {
    let origin = git(demo, &["remote", "get-url", "origin"]);
    git(Path::new(origin.trim()), &["branch", name, "main"]);
}

fn has_branch(view: &Entity<RepoView>, cx: &mut TestAppContext, name: &str) -> bool {
    view.read_with(cx, |view, _| {
        let refs = &view.snapshot().unwrap().refs;
        refs.iter().any(|r| r.name == name)
    })
}

#[gpui_kit::test]
fn nothing_starts_unless_it_is_asked_for(cx: &mut TestAppContext) {
    let f = open(cx, |_, _| {}, |_| {});
    f.tick(cx);
    assert_eq!(f.ran(cx), []);
    assert_eq!(f.label(cx, "toolbar-fetched"), None);
}

#[gpui_kit::test]
fn it_brings_what_is_new_without_a_word(cx: &mut TestAppContext) {
    let f = open(cx, every_ten, |demo| {
        never_fetched(demo);
        add_branch(demo, "brand-new");
    });
    assert_eq!(f.ran(cx), [(true, ActionEnd::Done)]);
    let view = f.view(cx);
    assert!(has_branch(&view, cx, "origin/brand-new"));
    assert_eq!(f.label(cx, "notifications"), None);
    let status = f.label(cx, "toolbar-fetched");
    assert_eq!(status.as_deref(), Some("fetch just now"));
    f.tick(cx);
    assert_eq!(f.ran(cx).len(), 1);

    view.update(cx, |view, cx| view.toggle_journal(cx));
    let line = f.label(cx, ("journal-entry", 0usize)).unwrap();
    assert!(line.starts_with("Fetch (auto), done, git fetch"), "{line}");
}

#[gpui_kit::test]
fn it_waits_for_its_time(cx: &mut TestAppContext) {
    let f = open(cx, every_ten, |demo| fetched(demo, minutes(3)));
    let status = f.label(cx, "toolbar-fetched");
    assert_eq!(status.as_deref(), Some("fetch 3 min ago"));
    assert_eq!(f.ran(cx), []);

    let late = open(cx, every_ten, |demo| fetched(demo, minutes(11)));
    assert_eq!(late.ran(cx), [(true, ActionEnd::Done)]);
}

#[gpui_kit::test]
fn a_window_behind_the_others_fetches_nothing(cx: &mut TestAppContext) {
    let f = open(cx, |_, _| {}, never_fetched);
    VisualTestContext::from_window(f.handle, cx).deactivate_window();
    cx.run_until_parked();
    f.turn_on();
    f.view(cx).update(cx, |view, cx| view.wake_auto_fetch(cx));
    f.tick(cx);
    assert_eq!(f.ran(cx), []);
    // Back in front, it is time.
    cx.update_window(f.handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(f.ran(cx), [(true, ActionEnd::Done)]);
}

#[gpui_kit::test]
fn only_the_tab_on_screen_is_fetched(cx: &mut TestAppContext) {
    let f = open(cx, |_, _| {}, never_fetched);
    let demo = f.view(cx);
    let other = f.root.path().join("other");
    git(f.root.path(), &["init", "-q", "-b", "main", "other"]);
    f.open_repo(cx, &other);
    cx.run_until_parked();
    f.turn_on();
    demo.update(cx, |view, cx| view.wake_auto_fetch(cx));
    f.tick(cx);
    let entries =
        |cx: &mut TestAppContext| demo.read_with(cx, |view, _| view.journal().shown(false).count());
    assert_eq!(entries(cx), 0);
    f.open_repo(cx, &f.demo);
    cx.run_until_parked();
    assert_eq!(entries(cx), 1);
}

#[gpui_kit::test]
fn a_repository_without_a_remote_has_nothing_to_fetch(cx: &mut TestAppContext) {
    let f = open(cx, every_ten, |demo| {
        never_fetched(demo);
        git(demo, &["remote", "remove", "origin"]);
    });
    f.tick(cx);
    assert_eq!(f.ran(cx), []);
}

#[gpui_kit::test]
fn an_action_of_the_user_comes_first(cx: &mut TestAppContext) {
    let f = open(
        cx,
        |_, _| {},
        |demo| {
            never_fetched(demo);
            // A server that takes its time.
            let slow = "sleep 20; git-upload-pack";
            git(demo, &["config", "remote.origin.uploadpack", slow]);
            git(demo, &["config", "user.name", "Dana"]);
            git(demo, &["config", "user.email", "dana@example.test"]);
        },
    );
    f.turn_on();
    let view = f.view(cx);
    view.update(cx, |view, cx| view.wake_auto_fetch(cx));
    // One step at a time, until it has begun.
    while !view.read_with(cx, |view, _| view.is_fetching_quietly()) {
        assert!(cx.executor().tick(), "nothing starts");
    }
    std::fs::write(f.demo.join("new.txt"), "new").unwrap();
    git(&f.demo, &["add", "new.txt"]);
    let head = || {
        git(&f.demo, &["log", "-1", "--format=%s"])
            .trim()
            .to_owned()
    };
    let before = head();
    let message = "made meanwhile".to_owned();
    let commit = GitAction::Commit { message };
    view.update(cx, |view, cx| view.run_action(commit, cx));
    cx.run_until_parked();
    assert_eq!(head(), "made meanwhile");
    let ran = f.ran(cx);
    assert_eq!(ran[0], (false, ActionEnd::Done));
    assert!(ran[1..].iter().all(|it| *it == (true, ActionEnd::Stopped)));

    // It is taken up again at the next tick, and what was done can still be undone.
    git(&f.demo, &["config", "--unset", "remote.origin.uploadpack"]);
    f.tick(cx);
    assert_eq!(f.ran(cx)[0], (true, ActionEnd::Done));
    view.update(cx, |view, cx| view.undo_last(cx));
    cx.run_until_parked();
    assert_eq!(head(), before);
}

#[gpui_kit::test]
fn a_server_out_of_reach_is_tried_again_without_a_word(cx: &mut TestAppContext) {
    let f = open(cx, every_ten, |demo| {
        fetched(demo, minutes(40));
        let gone = ["remote", "set-url", "origin", "http://127.0.0.1:1/a.git"];
        git(demo, &gone);
    });
    assert_eq!(f.ran(cx), [(true, ActionEnd::Failed)]);
    assert_eq!(f.label(cx, "notifications"), None);
    assert_eq!(f.label(cx, "fetch-paused"), None);
    let status = f.label(cx, "toolbar-fetched");
    assert_eq!(status.as_deref(), Some("last fetch 40 min ago"));
    // Not before its time.
    f.tick(cx);
    assert_eq!(f.ran(cx).len(), 1);
}

#[gpui_kit::test]
fn it_asks_nothing_and_waits_for_a_fetch_of_the_user(cx: &mut TestAppContext) {
    let served = tempfile::tempdir().unwrap();
    let folder = make_demo(served.path()).with_file_name("");
    let server = WebServer::start(&folder, "me", "token");
    let address = server.address("origin.git");
    let follow = |demo: &Path| {
        never_fetched(demo);
        git(demo, &["remote", "set-url", "origin", &address]);
        git(demo, &["config", "credential.helper", ""]);
    };
    let f = open(cx, every_ten, follow);
    assert_eq!(f.label(cx, "ask-confirm"), None);
    assert_eq!(f.ran(cx), [(true, ActionEnd::Failed)]);
    let pill = f.label(cx, "fetch-paused");
    assert_eq!(pill.as_deref(), Some("Automatic fetch paused"));
    f.tick(cx);
    assert_eq!(f.ran(cx).len(), 1);

    f.click(cx, "fetch-paused");
    let text = f.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("The fetch needs an answer"), "{text}");
    f.click(cx, "paused-journal");
    assert!(f.view(cx).read_with(cx, |view, _| view.is_journal_shown()));

    // The user fetches: now something can be asked.
    f.click(cx, "fetch-paused");
    f.click(cx, "prompt-confirm");
    assert!(f.label(cx, "ask-confirm").is_some());
    f.type_and_enter(cx, "me");
    f.type_and_enter(cx, "token");
    assert_eq!(f.label(cx, "fetch-paused"), None);
    assert_eq!(f.ran(cx)[0], (false, ActionEnd::Done));

    // What the user typed is used by itself from now on. Refused, it is not forgotten.
    let known = open(cx, every_ten, follow);
    assert_eq!(known.ran(cx), [(true, ActionEnd::Done)]);
    server.change_login("me", "another");
    let refused = open(cx, every_ten, follow);
    assert_eq!(refused.label(cx, "ask-confirm"), None);
    refused.click(cx, "fetch-paused");
    let text = refused.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("The fetch needs an answer"), "{text}");
    server.change_login("me", "token");
    server.refuse(Some(403));
    let kept_out = open(cx, every_ten, follow);
    server.refuse(None);
    kept_out.click(cx, "fetch-paused");
    let text = kept_out.label(cx, "prompt-text").unwrap();
    assert!(!text.starts_with("The fetch needs an answer"), "{text}");
    let again = open(cx, every_ten, follow);
    assert_eq!(again.ran(cx), [(true, ActionEnd::Done)]);
}

#[gpui_kit::test]
fn one_repository_can_be_left_out(cx: &mut TestAppContext) {
    let f = open(cx, every_ten, |demo| fetched(demo, minutes(3)));
    let entry = "Automatic Fetch in This Repository";
    choose_in_menu(cx, f.handle, "pull-menu", entry);
    assert!(f.settings().auto_fetch_off.contains(&f.demo));
    assert_eq!(f.label(cx, "toolbar-fetched"), None);
    choose_in_menu(cx, f.handle, "pull-menu", entry);
    assert!(f.settings().auto_fetch_off.is_empty());
    assert!(f.label(cx, "toolbar-fetched").is_some());
}

#[gpui_kit::test]
fn who_had_fluxio_before_is_told_once(cx: &mut TestAppContext) {
    let known = |settings: &mut Settings, _: &Path| settings.welcomed = true;
    let f = open(cx, known, |_| {});
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Fluxio can fetch by itself"));
    assert!(f.settings().auto_fetch_told);
    assert_eq!(f.settings().auto_fetch, AutoFetch::Off);
    f.click(cx, ("notification-auto-fetch-yes", 0usize));
    assert_eq!(f.settings().auto_fetch, AutoFetch::Ten);
    assert!(f.label(cx, "toolbar-fetched").is_some());

    let told = |settings: &mut Settings, _: &Path| {
        settings.welcomed = true;
        settings.auto_fetch_told = true;
    };
    let again = open(cx, told, |_| {});
    assert_eq!(again.label(cx, "notifications"), None);
}
