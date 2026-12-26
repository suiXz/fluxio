mod common;

use std::path::{Path, PathBuf};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use common::{as_if_on, git, open_repo, open_test_window};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::open_with::FileManager;
use fluxio_app::ui::branch_actions::Prompt;
use fluxio_app::ui::repo_view::{RepoEvent, RepoView};
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::GixRepository;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, ElementId, Entity, MouseButton, OperatingSystem,
    TestAppContext,
};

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

/// The same, once `change` has run on the main and the linked folders.
fn open_after(cx: &mut TestAppContext, change: impl FnOnce(&Path, &Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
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

#[gpui_kit::test]
fn the_menu_shows_the_folder_in_the_file_manager_of_the_system(cx: &mut TestAppContext) {
    let shown = Rc::new(RefCell::new(Vec::new()));
    let seen = shown.clone();
    let show = move |path: &Path, _: &mut App| seen.borrow_mut().push(path.to_path_buf());
    cx.update(|cx| cx.set_global(FileManager(Rc::new(show))));
    for (os, entry) in [
        (OperatingSystem::Mac, "Show in Finder"),
        (OperatingSystem::Linux, "Show in the File Manager"),
        (OperatingSystem::Windows, "Show in File Explorer"),
    ] {
        as_if_on(cx, os);
        let f = open(cx);
        f.choose(cx, Fixture::row(&f.linked), entry);
        assert_eq!(shown.borrow_mut().pop(), Some(f.linked.clone()), "{os:?}");
    }
}

/// The repository alone in a window, its linked worktree with a commit of its own, so that its
/// branch has its own graph label; gives the tabs it asks for.
struct Alone {
    _dir: tempfile::TempDir,
    main: PathBuf,
    linked: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
    asked: Rc<RefCell<Vec<PathBuf>>>,
    closed: Rc<RefCell<Vec<PathBuf>>>,
}

fn alone(cx: &mut TestAppContext) -> Alone {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    let main = root.join("app");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&main, &["branch", "topic"]);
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
    let closed = Rc::new(RefCell::new(Vec::new()));
    let shut = closed.clone();
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(|_| GitPrograms {
                lfs: None,
                programs: vec![GitProgram {
                    path: "git".into(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        });
        cx.subscribe(&view, move |_, event: &RepoEvent, _| match event {
            RepoEvent::OpenRepo(path) => seen.borrow_mut().push(path.clone()),
            RepoEvent::CloseRepo(path) => shut.borrow_mut().push(path.clone()),
            RepoEvent::Asks => {}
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
        view,
        asked,
        closed,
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
        self.on_window(cx, |window, cx| window.click(id, cx));
    }

    /// Chooses an entry of the menu opened by a right click.
    fn choose(&self, cx: &mut TestAppContext, target: impl Into<ElementId>, entry: &str) {
        let target = target.into();
        self.on_window(cx, |window, cx| window.right_click(target, cx));
        self.on_window(cx, |window, cx| {
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        });
    }

    /// Types in a field of the open window, over what is there.
    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        let select_all = "secondary-a";
        self.click(cx, field);
        self.on_window(cx, |window, cx| window.press(select_all, cx));
        self.on_window(cx, |window, cx| window.input(text, cx));
    }

    fn folder(&self, cx: &mut TestAppContext) -> String {
        let view = self.view.clone();
        cx.update(move |cx| {
            let view = view.read(cx);
            let Some(Prompt::Worktree(prompt)) = view.prompt() else {
                return String::new();
            };
            prompt.folder_text(cx)
        })
    }

    /// Reads the repository again, after a change made behind its back.
    fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn offers(&self, cx: &mut TestAppContext, target: impl Into<ElementId>, entry: &str) -> bool {
        let target = target.into();
        self.on_window(cx, |window, cx| window.right_click(target, cx));
        let found = cx
            .update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                window.try_find_by_label(entry).is_some()
            })
            .unwrap();
        self.on_window(cx, |window, cx| window.press("escape", cx));
        found
    }

    fn worktree_list(&self) -> String {
        git(&self.main, &["worktree", "list", "--porcelain"])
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

#[gpui_kit::test]
fn a_worktree_with_a_new_branch_is_added_from_a_commit_and_opened(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, ("commit-row", 1usize), "New Worktree Here…");
    let root = f.main.parent().unwrap().to_path_buf();
    f.type_in(cx, "worktree-branch", "fix/menu");
    assert_eq!(
        f.folder(cx),
        root.join("app-fix-menu").display().to_string()
    );
    f.click(cx, "prompt-confirm");
    assert_eq!(f.label(cx, "prompt"), None);
    let added = root.join("app-fix-menu");
    assert!(f.worktree_list().contains("branch refs/heads/fix/menu"));
    assert_eq!(f.outcome(), (vec![added], "main".into()));
}

#[gpui_kit::test]
fn a_free_branch_gets_its_worktree_and_the_tab_box_is_remembered(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, "ref:topic", "New Worktree for topic…");
    let root = f.main.parent().unwrap().to_path_buf();
    assert_eq!(f.folder(cx), root.join("app-topic").display().to_string());
    assert_eq!(
        f.label(cx, "worktree-open-tab").as_deref(),
        Some("☑ Open in a tab")
    );
    f.click(cx, "worktree-open-tab");
    f.click(cx, "prompt-confirm");
    assert!(f.worktree_list().contains("branch refs/heads/topic"));
    assert_eq!(f.outcome(), (Vec::new(), "main".into()));
    f.choose(cx, ("commit-row", 1usize), "New Worktree Here…");
    assert_eq!(
        f.label(cx, "worktree-open-tab").as_deref(),
        Some("☐ Open in a tab")
    );
}

#[gpui_kit::test]
fn a_taken_branch_or_a_full_folder_is_refused_before_git_runs(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, ("commit-row", 1usize), "New Worktree Here…");
    f.type_in(cx, "worktree-branch", "topic");
    assert_eq!(
        f.label(cx, "worktree-error").as_deref(),
        Some("There is already a branch named topic.")
    );
    f.type_in(cx, "worktree-branch", "fresh");
    f.type_in(cx, "worktree-folder", f.main.to_str().unwrap());
    assert_eq!(
        f.label(cx, "worktree-error").as_deref(),
        Some("This folder is not empty.")
    );
    f.type_in(cx, "worktree-folder", "relative/place");
    assert_eq!(
        f.label(cx, "worktree-error").as_deref(),
        Some("A worktree folder must be given in full.")
    );
    f.click(cx, "prompt-confirm");
    assert!(f.label(cx, "prompt").is_some());
}

#[gpui_kit::test]
fn the_section_adds_a_detached_worktree_on_head(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, "section:Worktrees", "New Worktree…");
    f.click(cx, "worktree-detached");
    assert_eq!(f.label(cx, "worktree-branch"), None);
    f.click(cx, "prompt-confirm");
    assert!(f.worktree_list().contains("detached"));
}

#[gpui_kit::test]
fn a_busy_or_current_branch_offers_no_new_worktree(cx: &mut TestAppContext) {
    let f = alone(cx);
    cx.update(|cx| {
        let view = f.view.read(cx);
        let refs = &view.snapshot().unwrap().refs;
        let source = |name: &str| {
            let git_ref = refs.iter().find(|r| r.name == name).unwrap();
            view.worktree_source(git_ref)
        };
        assert_eq!(source("main"), None);
        assert_eq!(source("fix/login"), None);
        assert!(source("topic").is_some());
    });
}

fn linked_row(f: &Alone) -> ElementId {
    ElementId::Name(format!("worktree:{}", f.linked.display()).into())
}

#[gpui_kit::test]
fn a_clean_worktree_is_deleted_and_its_tab_closed_first(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, linked_row(&f), "Delete Worktree…");
    assert_eq!(
        f.label(cx, "prompt-text").as_deref(),
        Some(
            format!(
                "The folder {} is deleted from the disk. The branch fix/login and its commits \
                 stay: adding the worktree again brings them back.",
                f.linked.display()
            )
            .as_str()
        )
    );
    assert_eq!(f.label(cx, "prompt-warning"), None);
    f.click(cx, "prompt-confirm");
    assert_eq!(*f.closed.borrow(), vec![f.linked.clone()]);
    assert!(!f.linked.exists());
    assert!(!f.worktree_list().contains("app-fix-login"));
    assert!(git(&f.main, &["branch", "--list", "fix/login"]).contains("fix/login"));
}

#[gpui_kit::test]
fn a_changed_worktree_says_what_is_lost_and_is_deleted_anyway(cx: &mut TestAppContext) {
    let f = alone(cx);
    std::fs::write(f.linked.join("notes.txt"), "draft").unwrap();
    f.choose(cx, linked_row(&f), "Delete Worktree…");
    assert_eq!(
        f.label(cx, "prompt-warning").as_deref(),
        Some("Changed or untracked, lost for good: 1 file.")
    );
    assert_eq!(
        f.label(cx, "prompt-confirm").as_deref(),
        Some("Delete Anyway")
    );
    f.click(cx, "prompt-confirm");
    assert!(!f.linked.exists());
}

#[gpui_kit::test]
fn a_locked_worktree_says_why_and_is_unlocked_to_be_deleted(cx: &mut TestAppContext) {
    let f = alone(cx);
    let path = f.linked.to_str().unwrap();
    git(
        &f.main,
        &["worktree", "lock", "--reason", "on a USB disk", path],
    );
    f.reload(cx);
    f.choose(cx, linked_row(&f), "Delete Worktree…");
    assert_eq!(
        f.label(cx, "prompt-warning").as_deref(),
        Some("The worktree is locked (on a USB disk): deleting it unlocks it.")
    );
    f.click(cx, "prompt-confirm");
    assert!(!f.linked.exists());
    assert!(!f.worktree_list().contains("app-fix-login"));
}

#[gpui_kit::test]
fn the_main_and_the_current_worktree_cannot_be_deleted(cx: &mut TestAppContext) {
    let f = alone(cx);
    let main = ElementId::Name(format!("worktree:{}", f.main.display()).into());
    assert!(!f.offers(cx, main, "Delete Worktree…"));
    assert!(f.offers(cx, linked_row(&f), "Delete Worktree…"));
}

#[gpui_kit::test]
fn a_missing_worktree_is_cleaned_up_unless_locked(cx: &mut TestAppContext) {
    let f = alone(cx);
    let prunable =
        |f: &Alone, cx: &mut TestAppContext| cx.read(|cx| f.view.read(cx).has_prunable_worktree());
    assert!(!prunable(&f, cx));
    std::fs::remove_dir_all(&f.linked).unwrap();
    let path = f.linked.to_str().unwrap();
    git(&f.main, &["worktree", "lock", path]);
    f.reload(cx);
    assert!(!prunable(&f, cx));
    assert!(!f.offers(cx, linked_row(&f), "Delete Worktree…"));
    git(&f.main, &["worktree", "unlock", path]);
    f.reload(cx);
    assert!(prunable(&f, cx));
    f.choose(cx, linked_row(&f), "Clean Up");
    assert!(!f.worktree_list().contains("app-fix-login"));
}

#[gpui_kit::test]
fn the_section_cleans_up_the_missing_worktrees(cx: &mut TestAppContext) {
    let f = alone(cx);
    std::fs::remove_dir_all(&f.linked).unwrap();
    f.reload(cx);
    f.choose(cx, "section:Worktrees", "Clean Up Missing Worktrees");
    assert!(!f.worktree_list().contains("app-fix-login"));
}

#[gpui_kit::test]
fn the_tab_of_a_deleted_worktree_closes(cx: &mut TestAppContext) {
    let f = open(cx);
    f.open(cx, &f.linked.clone());
    f.open(cx, &f.main.clone());
    assert_eq!(f.tabs(cx), ["app", "app-fix-login"]);
    let linked = f.linked.clone();
    cx.update_window(f.handle, |_, window, cx| {
        f.workspace.update(cx, |workspace, cx| {
            workspace.close_repo(&linked, window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.tabs(cx), ["app"]);
    assert_eq!(f.shown_tab(cx), Some(0));
}

#[gpui_kit::test]
fn a_worktree_is_locked_with_a_reason_then_unlocked(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, linked_row(&f), "Lock…");
    f.type_in(cx, "lock-reason", "on a disk");
    f.on_window(cx, |window, cx| window.press("enter", cx));
    assert!(f.worktree_list().contains("locked on a disk"));
    assert!(!f.offers(cx, linked_row(&f), "Lock…"));

    f.choose(cx, linked_row(&f), "Unlock — on a disk");
    assert!(!f.worktree_list().contains("locked"));
}

#[gpui_kit::test]
fn a_worktree_is_locked_without_a_reason(cx: &mut TestAppContext) {
    let f = alone(cx);
    f.choose(cx, linked_row(&f), "Lock…");
    f.click(cx, "prompt-confirm");
    assert!(f.worktree_list().contains("locked"));
    f.choose(cx, linked_row(&f), "Unlock");
    assert!(!f.worktree_list().contains("locked"));
}

#[gpui_kit::test]
fn the_main_worktree_is_never_locked(cx: &mut TestAppContext) {
    let f = alone(cx);
    let main = ElementId::Name(format!("worktree:{}", f.main.display()).into());
    assert!(!f.offers(cx, main, "Lock…"));
}

#[gpui_kit::test]
fn a_worktree_takes_its_branch_along_and_undo_brings_the_branch_back(cx: &mut TestAppContext) {
    let f = alone(cx);
    let tip = git(&f.main, &["rev-parse", "fix/login"]);
    f.choose(cx, linked_row(&f), "Delete Worktree…");
    assert_eq!(f.label(cx, "worktree-branch-note"), None);
    f.click(cx, ("worktree-branch", 0usize));
    assert_eq!(
        f.label(cx, "worktree-branch-note").as_deref(),
        Some("1 commit is only on this branch. Undo brings back the branch, not the folder.")
    );
    f.click(cx, "prompt-confirm");
    assert!(!f.linked.exists());
    assert!(git(&f.main, &["branch", "--list", "fix/login"]).is_empty());

    cx.update(|cx| f.view.update(cx, |view, cx| view.undo_last(cx)));
    cx.run_until_parked();
    assert_eq!(git(&f.main, &["rev-parse", "fix/login"]), tip);
    assert!(!f.linked.exists());
}
