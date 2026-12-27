mod common;

use std::path::PathBuf;

use common::{choose_in_menu, git, menu_items, open_demo, with_git};
use fluxio_app::ui::actions::install_menus;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::FlowKind;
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
        let select_all = "secondary-a";
        self.click(cx, field);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(select_all, cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn prepare(&self, cx: &mut TestAppContext) {
        self.ask(cx);
        self.click(cx, "prompt-confirm");
    }

    /// Opens the window that prepares GitFlow, or that changes its settings.
    fn ask(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| view.ask_flow(window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn start(&self, cx: &mut TestAppContext, kind: FlowKind, name: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.ask_start_flow(kind, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        self.type_in(cx, "flow-start-name", name);
    }

    fn head(&self) -> String {
        git(&self.demo, &["branch", "--show-current"]).trim().into()
    }

    fn tip(&self, name: &str) -> String {
        git(&self.demo, &["rev-parse", name]).trim().into()
    }
}

#[gpui_kit::test]
fn gitflow_takes_no_room_until_it_is_prepared(cx: &mut TestAppContext) {
    let f = open(cx);
    assert!(!f.shows(cx, "section:GitFlow"));
    cx.update(install_menus);
    let items = cx.update(|cx| menu_items(cx, "Repository"));
    assert!(items.contains(&"Set Up GitFlow…".to_owned()), "{items:?}");
}

#[gpui_kit::test]
fn preparing_creates_develop_and_shows_the_section(cx: &mut TestAppContext) {
    let f = open(cx);
    let (head, main) = (f.head(), f.tip("main"));
    f.ask(cx);
    let text = f.label(cx, "prompt-text");
    assert!(text.contains("develop will be created from main"), "{text}");
    f.click(cx, "prompt-confirm");
    assert_eq!(
        f.label(cx, ("notification-title", 0usize)),
        "GitFlow is ready"
    );
    assert_eq!((f.head(), f.tip("develop")), (head, main));
    let prefix = git(&f.demo, &["config", "--local", "gitflow.prefix.feature"]);
    assert_eq!(prefix.trim(), "feature/");
    assert!(f.shows(cx, "section:GitFlow") && !f.shows(cx, "folder:Local:feature"));
    assert_eq!(f.label(cx, "flow-group:release"), "Releases, None");
    assert_eq!(f.label(cx, "flow-group:feature"), "Features");
}

#[gpui_kit::test]
fn names_that_cannot_work_are_refused(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask(cx);
    for (field, typed, error) in [
        ("flow-main", "nowhere", "There is no branch named nowhere"),
        ("flow-main", "main", ""),
        ("flow-develop", "main", "need different names"),
        ("flow-develop", "develop", ""),
        ("flow-release", "feature/", "need different prefixes"),
        ("flow-release", "a..b/", "does not accept this name"),
    ] {
        f.type_in(cx, field, typed);
        match error {
            "" => assert!(!f.shows(cx, "flow-error"), "{field} {typed}"),
            _ => {
                let shown = f.label(cx, "flow-error");
                assert!(shown.contains(error), "{shown}");
            }
        }
    }
    f.click(cx, "prompt-confirm");
    assert!(git(&f.demo, &["branch", "--list", "develop"]).is_empty());
}

#[gpui_kit::test]
fn a_feature_starts_from_develop(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop", "main~1"]);
    f.prepare(cx);
    let from = f.tip("develop");
    f.start(cx, FlowKind::Feature, "export-pdf");
    assert_eq!(
        f.label(cx, "prompt-text"),
        "Creates feature/export-pdf from develop, and checks it out."
    );
    f.click(cx, "prompt-confirm");
    assert_eq!(
        (f.head(), f.tip("HEAD")),
        ("feature/export-pdf".to_owned(), from)
    );
    assert!(f.shows(cx, "ref:feature/export-pdf"));
    assert_eq!(
        f.label(cx, ("notification-title", 1usize)),
        "Feature started"
    );
}

#[gpui_kit::test]
fn a_hotfix_starts_from_main(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop", "main~1"]);
    f.prepare(cx);
    choose_in_menu(cx, f.handle, "flow-start", "Hotfix… (from main)");
    f.type_in(cx, "flow-start-name", "1.0.1");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.head(), "hotfix/1.0.1");
    assert_eq!(f.tip("HEAD"), f.tip("main"));
}

#[gpui_kit::test]
fn a_name_that_is_taken_is_not_started(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "release/1.0"]);
    f.prepare(cx);
    let head = f.head();
    f.start(cx, FlowKind::Release, "1.0");
    let error = f.label(cx, "flow-error");
    assert!(error.contains("release/1.0"), "{error}");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.head(), head);
}

#[gpui_kit::test]
fn settings_of_another_tool_are_left_alone(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop"]);
    for (key, value) in [
        ("gitflow.version", "1.0"),
        ("gitflow.branch.main.type", "base"),
        ("gitflow.branch.develop.type", "base"),
        ("gitflow.branch.develop.parent", "main"),
    ] {
        f.git(cx, &["config", "--local", key, value]);
    }
    f.ask(cx);
    assert!(!f.shows(cx, "flow-main"));
}
