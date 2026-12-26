mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, open_test_window};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::settings::Settings;
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::programs::{GitProgram, GitPrograms, Lfs, TerminalEnv};
use fluxio_testkit::{program, slashed};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    settings: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// The welcome screen, a repository `lib` to clone, and a git whose SSH knows no server.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    let lib = root.join("lib");
    std::fs::create_dir(&lib).unwrap();
    git(&lib, &["init", "-q", "-b", "main"]);
    git(&lib, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let refuses = "echo 'Host key verification failed.' >&2; exit 255";
    let ssh = slashed(&program(&root.join("ssh"), refuses));
    let options = format!("-c protocol.file.allow=always -c core.sshCommand='{ssh}'");
    let (loses, line) = (slashed(&root.join("loses")), "Error downloading object");
    let script = format!(
        "git {options} \"$@\" || exit\n\
         case $1 in clone) [ -e '{loses}' ] && echo '{line}: b.psd (4d7a214): missing object' >&2;; esac\n\
         exit 0"
    );
    let program = program(&root.join("git-for-tests"), &script);
    let settings = root.join("settings");
    Settings::default().save(&settings).unwrap();
    cx.update(fluxio_app::ui::actions::bind_keys);
    let settings_dir = settings.clone();
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| {
            let mut workspace = Workspace::new(settings_dir, window, cx);
            workspace.restore(window, cx);
            workspace
        })
    });
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| GitPrograms {
                lfs: None,
                programs: vec![GitProgram {
                    path: program.clone(),
                    version: "test".into(),
                }],
                env: TerminalEnv {
                    lfs: Lfs::Ready,
                    ..Default::default()
                },
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        root,
        settings,
        handle,
        workspace,
    }
}

impl Fixture {
    /// Clicks, and leaves what it starts waiting.
    fn press_button(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.press_button(cx, id);
        cx.run_until_parked();
    }

    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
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

    fn path(&self, name: &str) -> String {
        self.root.join(name).display().to_string()
    }

    /// Whether the form says that `name` will be created in the folder `new`.
    fn goes_to(&self, cx: &mut TestAppContext, name: &str) -> bool {
        let folder = self.root.join("new").join(name);
        self.label(cx, "clone-folder") == format!("Will be created: {}", folder.display())
    }

    /// Fills the form, to clone `address` in the folder `new`.
    fn fill(&self, cx: &mut TestAppContext, address: &str) {
        self.click(cx, "clone-repo");
        self.type_in(cx, "clone-address", address);
        self.type_in(cx, "clone-parent", &self.path("new"));
    }
}

#[gpui_kit::test]
fn a_repository_is_cloned_from_the_welcome_screen(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "clone-repo");
    assert_eq!(f.label(cx, "prompt-title"), "Clone a repository");
    f.type_in(cx, "clone-address", &format!("{}/", f.path("lib")));
    f.type_in(cx, "clone-parent", &f.path("new"));
    assert!(f.goes_to(cx, "lib"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "commit-list"));
    assert_eq!(f.label(cx, ("tab", 0usize)), "lib");
    assert!(!f.shows(cx, "clone-view") && !f.shows(cx, "dialog"));
    let settings = Settings::load(&f.settings);
    let folder = f.root.join("new").join("lib");
    assert_eq!(settings.recent, std::slice::from_ref(&folder));
    assert_eq!(settings.session.tabs, [folder]);
    assert_eq!(settings.clone_folder, Some(f.root.join("new")));
}

#[gpui_kit::test]
fn the_name_follows_the_address_until_it_is_typed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, "https://example.test/team/parser.git");
    assert!(f.goes_to(cx, "parser"));
    f.type_in(cx, "clone-name", "mine");
    f.type_in(cx, "clone-address", "https://example.test/team/other.git");
    assert!(f.goes_to(cx, "mine"));
}

#[gpui_kit::test]
fn a_folder_that_cannot_be_used_is_refused(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, &f.path("lib"));
    f.type_in(cx, "clone-parent", &f.path(""));
    assert_eq!(f.label(cx, "clone-error"), "This folder is not empty.");
    f.type_in(cx, "clone-name", "../out");
    let bad = "Give the name of one folder, without a path.";
    assert_eq!(f.label(cx, "clone-error"), bad);
    f.type_in(cx, "clone-name", "copy");
    f.type_in(cx, "clone-parent", "somewhere");
    assert!(f.shows(cx, "clone-error"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "dialog") && !f.shows(cx, "clone-view"));
}

#[gpui_kit::test]
fn escape_closes_the_window_and_the_shortcut_opens_it(cx: &mut TestAppContext) {
    let f = open(cx);
    f.key(cx, "secondary-shift-o");
    assert!(f.shows(cx, "clone-address"));
    f.key(cx, "escape");
    assert!(!f.shows(cx, "clone-address") && f.shows(cx, "welcome"));
}

#[gpui_kit::test]
fn a_failed_clone_is_explained_then_corrected(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, "ssh://git:secret@example.test/lib.git");
    f.click(cx, "clone-submodules");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.label(cx, "clone-heading"), "lib could not be cloned");
    assert_eq!(f.label(cx, ("tab", 0usize)), "lib · failed");
    let known = "This SSH server is not known to your computer yet.";
    assert!(f.label(cx, "clone-explained").starts_with(known));
    assert!(f.label(cx, "clone-said").contains("Host key"));
    assert!(!f.label(cx, "clone-from").contains("secret"));
    assert!(Settings::load(&f.settings).session.tabs.is_empty());
    f.click(cx, "clone-retry");
    assert!(f.shows(cx, "clone-explained"));
    f.click(cx, "clone-edit");
    assert!(f.goes_to(cx, "lib"));
    assert!(f.label(cx, "clone-submodules").starts_with('☐'));
    f.type_in(cx, "clone-address", &f.path("lib"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "commit-list"));
}

#[gpui_kit::test]
fn a_failed_clone_can_be_closed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, "ssh://example.test/lib.git");
    f.click(cx, "prompt-confirm");
    f.click(cx, "clone-close");
    assert!(f.shows(cx, "welcome") && !f.shows(cx, "tab-bar"));
}

#[gpui_kit::test]
fn a_stopped_clone_leaves_neither_tab_nor_folder(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, &f.path("lib"));
    f.press_button(cx, "prompt-confirm");
    assert_eq!(f.label(cx, "clone-heading"), "Cloning lib");
    assert_eq!(f.label(cx, "clone-progress"), "Connecting");
    f.press_button(cx, "clone-stop");
    assert!(!f.shows(cx, "clone-stop"));
    cx.run_until_parked();
    assert!(f.shows(cx, "welcome"));
    assert!(!f.root.join("new/lib").exists());
}

#[gpui_kit::test]
fn closing_the_tab_or_the_window_of_a_clone_asks_first(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fill(cx, &f.path("lib"));
    f.press_button(cx, "prompt-confirm");
    f.press_button(cx, ("tab-close", 0usize));
    assert_eq!(f.label(cx, "clone-stop"), "Stop the Clone");
    f.press_button(cx, "clone-stay");
    assert_eq!(f.label(cx, "clone-stop"), "Stop");
    let may_close = |cx: &mut TestAppContext| {
        cx.update_window(f.handle, |_, window, cx| {
            f.workspace
                .update(cx, |workspace, cx| workspace.may_close_window(window, cx))
        })
        .unwrap()
    };
    assert!(!may_close(cx));
    assert!(f.shows(cx, "clone-stay"));
    cx.run_until_parked();
    assert!(f.shows(cx, "commit-list"), "the clone went on");
    assert!(may_close(cx));
}

#[gpui_kit::test]
fn a_clone_goes_on_behind_another_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    cx.update_window(f.handle, |_, window, cx| {
        let lib = f.root.join("lib");
        f.workspace
            .update(cx, |workspace, cx| workspace.open_recent(&lib, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    f.key(cx, "secondary-shift-o");
    f.type_in(cx, "clone-address", &f.path("lib"));
    f.type_in(cx, "clone-parent", &f.path("new"));
    f.type_in(cx, "clone-name", "copy");
    f.press_button(cx, "prompt-confirm");
    f.press_button(cx, ("tab", 0usize));
    cx.run_until_parked();
    let shown = cx.update(|cx| f.workspace.read(cx).shown_tab());
    assert_eq!(shown, Some(0));
    assert_eq!(f.label(cx, ("tab", 1usize)), "copy");
    let tabs = Settings::load(&f.settings).session.tabs;
    assert_eq!(tabs, [f.root.join("lib"), f.root.join("new/copy")]);
}

#[gpui_kit::test]
fn a_missing_submodule_is_told_in_the_new_repository(cx: &mut TestAppContext) {
    let f = open(cx);
    let main = f.root.join("main");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    let lib = f.path("lib");
    let allow = ["-c", "protocol.file.allow=always"];
    let add = ["submodule", "add", "-q", &lib, "vendor"];
    git(&main, &[&allow[..], &add[..]].concat());
    git(&main, &["commit", "-q", "-m", "add lib"]);
    std::fs::remove_dir_all(&lib).unwrap();
    f.fill(cx, &f.path("main"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "commit-list"));
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title, "Cloned, but without all its submodules");
}

#[gpui_kit::test]
fn a_large_file_that_the_server_lacks_is_told_in_the_new_repository(cx: &mut TestAppContext) {
    let f = open(cx);
    std::fs::write(f.root.join("loses"), "").unwrap();
    f.fill(cx, &f.path("lib"));
    f.click(cx, "prompt-confirm");
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title, "Cloned, but not whole");
    let text = f.label(cx, ("notification-text", 0usize));
    assert!(
        text.starts_with("b.psd is not on the LFS server."),
        "{text}"
    );
    assert!(f.shows(cx, ("notification-retry", 0usize)));
}

#[gpui_kit::test]
fn a_clone_without_git_says_so(cx: &mut TestAppContext) {
    let f = open(cx);
    cx.update(common::without_git);
    f.fill(cx, &f.path("lib"));
    f.click(cx, "prompt-confirm");
    let none = "No git was found. Choose one in Settings.";
    assert_eq!(f.label(cx, "clone-explained"), none);
}

#[gpui_kit::test]
fn a_clone_of_the_last_commits_says_where_it_stops_and_gets_the_rest(cx: &mut TestAppContext) {
    let f = open(cx);
    let lib = f.root.join("lib");
    for i in 2..=70 {
        git(
            &lib,
            &["commit", "-q", "--allow-empty", "-m", &format!("c{i}")],
        );
    }
    f.fill(cx, &f.path("lib"));
    assert!(!f.shows(cx, "clone-count"));
    f.click(cx, "clone-last");
    f.type_in(cx, "clone-count", "0");
    assert!(f.shows(cx, "clone-count-error"));
    f.press_button(cx, "prompt-confirm");
    assert!(f.shows(cx, "clone-count"), "the form stays");
    f.type_in(cx, "clone-count", "3");
    f.press_button(cx, "prompt-confirm");
    let told = f.label(cx, "clone-scope");
    assert_eq!(told, "The last commits of each branch: 3");
    cx.run_until_parked();
    let view = cx.update(|cx| f.workspace.read(cx).active_repo().cloned());
    let view = view.unwrap();
    let count =
        |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).snapshot().unwrap().commits.len());
    assert_eq!(count(cx), 3);
    let end = f.label(cx, "incomplete-history");
    assert_eq!(end, "The history received stops here.");
    // Files to commit change nothing to it.
    std::fs::write(f.root.join("new/lib/file"), "").unwrap();
    view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).snapshot().unwrap().has_working()));
    assert!(f.shows(cx, "incomplete-history"));
    f.key(cx, "secondary-f");
    assert!(f.shows(cx, "search-incomplete"));
    f.click(cx, "incomplete-more");
    assert_eq!(count(cx), 53);
    view.update(cx, |view, cx| view.deepen(true, cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 70);
    assert!(!cx.update(|cx| view.read(cx).is_shallow()));
    assert!(!f.shows(cx, "incomplete-history"));
}

#[gpui_kit::test]
fn the_folders_of_a_clone_are_chosen_once_it_is_there(cx: &mut TestAppContext) {
    let f = open(cx);
    let lib = f.root.join("lib");
    for folder in ["app", "docs"] {
        std::fs::create_dir(lib.join(folder)).unwrap();
        std::fs::write(lib.join(folder).join("file"), "").unwrap();
    }
    git(&lib, &["add", "."]);
    git(&lib, &["commit", "-q", "-m", "folders"]);
    f.fill(cx, &f.path("lib"));
    f.click(cx, "clone-folders");
    f.press_button(cx, "prompt-confirm");
    let told = f.label(cx, "clone-scope");
    assert_eq!(told, "You will choose the folders next.");
    cx.run_until_parked();
    let copy = f.root.join("new/lib");
    assert!(!copy.join("app").exists() && !copy.join("docs").exists());
    f.click(cx, gpui_kit::ElementId::Name("folder:docs".into()));
    f.press_button(cx, "prompt-confirm");
    cx.run_until_parked();
    assert!(!copy.join("app").exists() && copy.join("docs/file").exists());
}

#[gpui_kit::test]
fn a_server_that_sends_the_old_files_too_is_told(cx: &mut TestAppContext) {
    let f = open(cx);
    git(
        &f.root.join("lib"),
        &["config", "uploadpack.allowFilter", "false"],
    );
    f.fill(cx, &f.path("lib"));
    f.click(cx, "clone-on-demand");
    f.press_button(cx, "prompt-confirm");
    let told = f.label(cx, "clone-scope");
    assert_eq!(told, "The old files will come on demand");
    cx.run_until_parked();
    let config = git(&f.root.join("new/lib"), &["config", "--list"]);
    assert!(config.contains("partialclonefilter=blob:none"));
    let said = f.label(cx, ("notification-title", 0usize));
    assert!(said.contains("Everything was received"), "{said}");
}
