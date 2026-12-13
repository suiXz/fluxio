mod common;

use std::path::{Path, PathBuf};

use common::{git, open_test_window};
use fluxio_app::ui::workspace::{Unwatched, Workspace};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    main: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// `app` holding `lib` in `vendor/lib` and `docs` in `vendor/docs`, `lib` one commit behind its
/// remote, `docs` never cloned; open in a window once `change` has run on `app`.
fn open_after(cx: &mut TestAppContext, change: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (lib, docs, main) = (root.join("lib"), root.join("docs"), root.join("app"));
    for repo in [&lib, &docs, &main] {
        std::fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        git(repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
    }
    let allow = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    for (repo, path) in [(&lib, "vendor/lib"), (&docs, "vendor/docs")] {
        git(
            &main,
            &[&allow[..], &[repo.to_str().unwrap(), path]].concat(),
        );
    }
    git(&main, &["commit", "-q", "-m", "add submodules"]);
    git(&main, &["submodule", "deinit", "-q", "--", "vendor/docs"]);
    git(&lib, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let sub = main.join("vendor/lib");
    git(&sub, &["fetch", "-q", "origin"]);
    git(&sub, &["checkout", "-q", "origin/main"]);
    change(&main);
    let settings = root.join("settings");
    cx.update(fluxio_app::ui::actions::bind_keys);
    // A clone takes longer than the watcher's delay, whose thread the test scheduler refuses.
    cx.update(|cx| cx.set_global(Unwatched));
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let fixture = Fixture {
        _dir: dir,
        main,
        handle,
        workspace,
    };
    fixture.open(cx, &fixture.main.clone());
    fixture
}

fn open(cx: &mut TestAppContext) -> Fixture {
    open_after(cx, |_| {})
}

fn row(path: &str) -> ElementId {
    ElementId::Name(format!("submodule:{path}").into())
}

fn badge(path: &str) -> ElementId {
    ElementId::Name(format!("submodule-state:{path}").into())
}

impl Fixture {
    fn open(&self, cx: &mut TestAppContext, path: &Path) {
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| workspace.open_recent(path, window, cx));
        })
        .unwrap();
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

    fn double_click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.double_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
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

    fn tabs(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..10usize)
            .map_while(|i| {
                self.shows(cx, ("tab", i))
                    .then(|| self.label(cx, ("tab", i)))
            })
            .collect()
    }
}

#[gpui_kit::test]
fn the_section_lists_each_submodule_with_what_it_needs(cx: &mut TestAppContext) {
    let f = open(cx);
    assert_eq!(f.label(cx, "section:Submodules"), "Submodules 2");
    assert!(f.shows(cx, row("vendor/docs")));
    assert_eq!(f.label(cx, badge("vendor/docs")), "not initialized");
    assert_eq!(f.label(cx, badge("vendor/lib")), "other commit ↑1");
}

#[gpui_kit::test]
fn an_up_to_date_submodule_has_no_badge(cx: &mut TestAppContext) {
    let f = open_after(cx, |main| {
        git(&main.join("vendor/lib"), &["checkout", "-q", "HEAD~1"]);
    });
    assert!(f.shows(cx, row("vendor/lib")));
    assert!(!f.shows(cx, badge("vendor/lib")));
}

#[gpui_kit::test]
fn no_section_without_a_submodule(cx: &mut TestAppContext) {
    let f = open_after(cx, |main| {
        for path in ["vendor/lib", "vendor/docs"] {
            git(main, &["rm", "-q", "-f", path]);
        }
        git(main, &["commit", "-q", "-m", "no submodules"]);
    });
    assert!(!f.shows(cx, "section:Submodules"));
}

#[gpui_kit::test]
fn a_double_click_opens_a_cloned_submodule_in_a_marked_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.double_click(cx, row("vendor/docs"));
    assert_eq!(f.tabs(cx), ["app"]);
    f.double_click(cx, row("vendor/lib"));
    assert_eq!(f.tabs(cx), ["app", "lib"]);
    assert!(!f.shows(cx, ("tab-submodule", 0usize)));
    assert_eq!(f.label(cx, ("tab-submodule", 1usize)), "Submodule of app");
}

#[gpui_kit::test]
fn the_menu_copies_the_url_and_opens_the_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, row("vendor/lib"), "Copy URL");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let lib = f.main.parent().unwrap().join("lib");
    assert_eq!(copied.as_deref(), lib.to_str());
    f.choose(cx, row("vendor/lib"), "Copy Path");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), f.main.join("vendor/lib").to_str());
    f.choose(cx, row("vendor/lib"), "Open in a Tab");
    assert_eq!(f.tabs(cx), ["app", "lib"]);
}
