mod common;

use std::path::{Path, PathBuf};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use common::{git, open_repo, open_test_window};
use fluxio_app::ui::repo_view::RepoEvent;
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    main: PathBuf,
    linked: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// A repository with a linked worktree on `fix/login`, open in a window.
fn open(cx: &mut TestAppContext) -> Fixture {
    open_after(cx, |_, _| {})
}

/// The same, once `change` has run on the main and the linked folders: the window is opened
/// last, so that its watcher sees no change.
fn open_after(cx: &mut TestAppContext, change: impl FnOnce(&Path, &Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let main = root.join("app");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    let quiet = [
        "-c",
        "maintenance.auto=false",
        "commit",
        "-q",
        "--allow-empty",
    ];
    git(&main, &[&quiet[..], &["-m", "first"]].concat());
    let linked = root.join("app-fix-login");
    let path = linked.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", "-b", "fix/login", path]);
    change(&main, &linked);
    let settings = root.join("settings");
    cx.update(fluxio_app::ui::actions::bind_keys);
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let fixture = Fixture {
        _dir: dir,
        main,
        linked,
        handle,
        workspace,
    };
    fixture.open(cx, &fixture.main.clone());
    fixture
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

    fn row(path: &Path) -> ElementId {
        ElementId::Name(format!("worktree:{}", path.display()).into())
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

    fn tabs(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..10usize)
            .map_while(|i| {
                self.shows(cx, ("tab", i))
                    .then(|| self.label(cx, ("tab", i)))
            })
            .collect()
    }

    fn shown_tab(&self, cx: &mut TestAppContext) -> Option<usize> {
        cx.read(|cx| self.workspace.read(cx).shown_tab())
    }
}

#[gpui_kit::test]
fn the_worktrees_section_lists_the_main_and_the_linked_one(cx: &mut TestAppContext) {
    let f = open(cx);
    assert!(f.shows(cx, "section:Worktrees"));
    assert_eq!(f.label(cx, "section:Worktrees"), "Worktrees 2");
    assert_eq!(
        f.label(cx, Fixture::row(&f.main)),
        f.main.display().to_string()
    );
    assert!(f.shows(cx, Fixture::row(&f.linked)));
    // A long path is cut, so that the row stays in the panel and can be clicked.
    let (row, panel) = cx
        .update_window(f.handle, |_, window, cx| {
            window.render_frame(cx);
            let row = window.find(Fixture::row(&f.linked)).bounds();
            (row, window.find("refs-scroll").bounds())
        })
        .unwrap();
    assert!(row.right() <= panel.right(), "{row:?} leaves {panel:?}");
}

#[gpui_kit::test]
fn no_worktrees_section_without_a_linked_worktree(cx: &mut TestAppContext) {
    let f = open_after(cx, |main, linked| {
        git(main, &["worktree", "remove", linked.to_str().unwrap()]);
    });
    assert!(!f.shows(cx, "section:Worktrees"));
}

#[gpui_kit::test]
fn a_double_click_opens_the_worktree_in_its_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.double_click(cx, Fixture::row(&f.linked));
    assert_eq!(f.tabs(cx), ["app", "app-fix-login"]);
    assert_eq!(f.shown_tab(cx), Some(1));
    // From the linked worktree, the main one is shown again in its own tab.
    f.double_click(cx, Fixture::row(&f.main));
    assert_eq!(f.tabs(cx), ["app", "app-fix-login"]);
    assert_eq!(f.shown_tab(cx), Some(0));
}

#[gpui_kit::test]
fn a_double_click_on_the_current_worktree_does_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.double_click(cx, Fixture::row(&f.main));
    assert_eq!(f.tabs(cx), ["app"]);
}

#[gpui_kit::test]
fn a_tab_of_a_linked_worktree_is_marked(cx: &mut TestAppContext) {
    let f = open(cx);
    f.open(cx, &f.linked.clone());
    assert!(!f.shows(cx, ("tab-worktree", 0usize)));
    assert_eq!(f.label(cx, ("tab-worktree", 1usize)), "Worktree of app");
}

#[gpui_kit::test]
fn a_missing_worktree_says_so(cx: &mut TestAppContext) {
    let f = open(cx);
    std::fs::remove_dir_all(&f.linked).unwrap();
    f.open(cx, &f.main.clone());
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    let repo = cx
        .read(|cx| f.workspace.read(cx).active_repo().cloned())
        .unwrap();
    cx.update(|cx| repo.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    f.double_click(cx, Fixture::row(&f.linked));
    assert_eq!(f.tabs(cx), ["app"]);
}

#[gpui_kit::test]
fn the_menu_opens_the_worktree_and_copies_its_path(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, Fixture::row(&f.linked), "Copy Path");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), f.linked.to_str());
    f.choose(cx, Fixture::row(&f.linked), "Open in a Tab");
    assert_eq!(f.tabs(cx), ["app", "app-fix-login"]);
}

/// The repository alone in a window without a watcher, its linked worktree with a commit of its
/// own, so that its branch has its own graph label; gives the tabs it asks for.
struct Alone {
    _dir: tempfile::TempDir,
    main: PathBuf,
    linked: PathBuf,
    handle: AnyWindowHandle,
    asked: Rc<RefCell<Vec<PathBuf>>>,
}

fn alone(cx: &mut TestAppContext) -> Alone {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let main = root.join("app");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let linked = root.join("app-fix-login");
    let path = linked.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", "-b", "fix/login", path]);
    git(
        &linked,
        &["commit", "-q", "--allow-empty", "-m", "login fix"],
    );
    let reader = Arc::new(GixRepository::open(&main).unwrap());
    let (handle, view) = open_repo(cx, reader, &main, &root.join("settings"));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &RepoEvent, _| match event {
            RepoEvent::OpenRepo(path) => seen.borrow_mut().push(path.clone()),
        })
        .detach();
        view.update(cx, |view, cx| view.toggle_folder("Local:fix", cx));
    });
    cx.run_until_parked();
    Alone {
        _dir: dir,
        main,
        linked,
        handle,
        asked,
    }
}

impl Alone {
    fn on_window(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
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

    /// The worktrees asked for, and the branch still checked out here.
    fn outcome(&self) -> (Vec<PathBuf>, String) {
        let branch = git(&self.main, &["branch", "--show-current"]);
        (self.asked.borrow().clone(), branch)
    }
}

#[gpui_kit::test]
fn a_branch_of_another_worktree_is_marked(cx: &mut TestAppContext) {
    let f = alone(cx);
    assert!(f.shows(cx, "busy:fix/login"));
    assert!(!f.shows(cx, "busy:main"));
    assert!(f.shows(cx, ("busy-label", 0usize)));
}

#[gpui_kit::test]
fn a_double_click_on_a_busy_branch_goes_to_its_worktree(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.on_window(cx, |window, cx| window.double_click("ref:fix/login", cx));
    assert_eq!(f.outcome(), (vec![f.linked.clone()], "main".into()));
}

#[gpui_kit::test]
fn a_double_click_on_a_busy_graph_label_goes_to_its_worktree(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.on_window(cx, |window, cx| {
        window.double_click(("ref-label", 0usize), cx)
    });
    assert_eq!(f.outcome(), (vec![f.linked.clone()], "main".into()));
}

#[gpui_kit::test]
fn the_menu_of_a_busy_branch_goes_to_its_worktree(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.on_window(cx, |window, cx| window.right_click("ref:fix/login", cx));
    f.on_window(cx, |window, cx| {
        let centre = window
            .find_by_label("Go to Worktree app-fix-login")
            .bounds()
            .center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    });
    assert_eq!(f.outcome(), (vec![f.linked.clone()], "main".into()));
}
