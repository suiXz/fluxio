//! Who commits: the profiles of the settings, the one a repository takes, and the one of a clone.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{choose_in_menu, git, open_test_window, resize};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::profiles::{DEFAULT, ProfileId, ProfileSigning};
use fluxio_app::settings::{Settings, SettingsDir};
use fluxio_app::ui::connections::SshFolder;
use fluxio_app::ui::settings_window::open_profiles;
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::programs::{GitProgram, GitPrograms};
use fluxio_testkit::{program, slashed};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// A user known everywhere as Alice, and `work/site` with a staged file.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&mut Settings, &Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    let site = root.join("work/site");
    std::fs::create_dir_all(&site).unwrap();
    git(&site, &["init", "-q", "-b", "main"]);
    git(&site, &["commit", "-q", "--allow-empty", "-m", "first"]);
    std::fs::write(site.join("page"), "hello\n").unwrap();
    git(&site, &["add", "page"]);
    let config = root.join("config");
    std::fs::write(
        &config,
        "[user]\n\tname = Alice\n\temail = alice@home.example\n",
    )
    .unwrap();
    let script = format!(
        "unset GIT_CONFIG_COUNT\nGIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL='{}' exec git \"$@\"",
        slashed(&config)
    );
    let program = program(&root.join("git-for-tests"), &script);
    let mut settings = Settings::default();
    prepare(&mut settings, &root);
    let settings_dir = root.join("settings");
    settings.save(&settings_dir).unwrap();
    std::fs::create_dir(root.join("ssh")).unwrap();
    cx.update(|cx| {
        cx.set_global(SettingsDir(settings_dir.clone()));
        cx.set_global(SshFolder(root.join("ssh")));
    });
    cx.update(fluxio_app::ui::actions::bind_keys);
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings_dir, window, cx))
    });
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| GitPrograms {
                programs: vec![GitProgram {
                    path: program.clone(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    Fixture {
        _dir: dir,
        root,
        handle,
        workspace,
    }
}

/// Adds the profile "Work", attached to the folder `work`.
fn work(settings: &mut Settings, root: &Path) {
    let id = settings.add_profile("Work".into(), "Alice Martin".into());
    settings.profile_mut(id).unwrap().email = "alice@work.example".into();
    settings.attach_folder(id, root.join("work"));
}

const WORK: ProfileId = 1;

impl Fixture {
    fn site(&self) -> PathBuf {
        self.root.join("work/site")
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.root.join("settings"))
    }

    fn open_site(&self, cx: &mut TestAppContext) {
        let site = self.site();
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| workspace.open_recent(&site, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
        let view = cx.update(|cx| self.workspace.read(cx).active_repo().cloned());
        view.unwrap().update(cx, |view, cx| view.select_working(cx));
        cx.run_until_parked();
    }

    fn window(&self) -> Shown {
        Shown(self.handle)
    }

    /// The settings, where the profiles are.
    fn page(&self, cx: &mut TestAppContext) -> Shown {
        cx.update(open_profiles);
        cx.run_until_parked();
        let windows = cx.update(|cx| cx.windows());
        let window = windows.into_iter().find(|window| *window != self.handle);
        let window = window.expect("settings window");
        // Tall enough to show the whole page.
        resize(cx, window, 880., 900.);
        Shown(window)
    }

    fn email(&self) -> Option<String> {
        let mut command = std::process::Command::new("git");
        let args = ["config", "--local", "--get", "user.email"];
        let said = command.current_dir(self.site()).args(args).output();
        let said = String::from_utf8(said.unwrap().stdout).unwrap();
        Some(said.trim().to_owned()).filter(|email| !email.is_empty())
    }

    /// The email address of the last commit, and its title.
    fn last(&self) -> String {
        git(&self.site(), &["log", "-1", "--format=%ae %s"])
            .trim()
            .to_owned()
    }
}

#[derive(Clone, Copy)]
struct Shown(AnyWindowHandle);

impl Shown {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Clicks a button of the messages, wherever its number.
    fn press(&self, cx: &mut TestAppContext, label: &str) {
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(centre, gpui_kit::MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        self.click(cx, field);
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            window.press("secondary-a", cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn says(&self, cx: &mut TestAppContext, label: &str) -> bool {
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            !window.find_all_by_label(label).is_empty()
        })
        .unwrap()
    }
}

#[gpui_kit::test]
fn nothing_shows_with_one_profile(cx: &mut TestAppContext) {
    let f = open(cx, |_, _| {});
    f.open_site(cx);
    assert!(f.window().label(cx, "commit-title").is_some());
    assert_eq!(f.window().label(cx, "commit-profile"), None);
    assert_eq!(f.email(), None);
}

#[gpui_kit::test]
fn a_repository_takes_the_profile_of_its_folder(cx: &mut TestAppContext) {
    let f = open(cx, work);
    f.open_site(cx);
    let window = f.window();
    assert_eq!(f.email().unwrap(), "alice@work.example");
    assert!(window.says(cx, "Work profile"));
    let chip = |cx: &mut TestAppContext| window.label(cx, "commit-profile").unwrap();
    assert_eq!(chip(cx), "Alice Martin · Work");

    window.press(cx, "Keep Personal");
    assert_eq!(f.email(), None);
    assert_eq!(chip(cx), "Alice · Personal");
    assert!(!window.says(cx, "Work profile"));
    assert_eq!(f.settings().repo_profiles[&f.site()], DEFAULT);
    // That was the answer: the commit does not ask again.
    window.type_in(cx, "commit-title", "Page");
    window.click(cx, "commit-button");
    assert_eq!(f.last(), "alice@home.example Page");
}

#[gpui_kit::test]
fn a_repository_with_an_identity_of_its_own_is_left_alone(cx: &mut TestAppContext) {
    let f = open(cx, work);
    git(&f.site(), &["config", "user.email", "a@own.example"]);
    f.open_site(cx);
    assert_eq!(f.email().unwrap(), "a@own.example");
    let chip = f.window().label(cx, "commit-profile").unwrap();
    assert_eq!(chip, "Alice <a@own.example>");
    f.window().type_in(cx, "commit-title", "Page");
    f.window().click(cx, "commit-button");
    assert_eq!(f.last(), "a@own.example Page");
}

#[gpui_kit::test]
fn a_commit_with_another_profile_asks_once(cx: &mut TestAppContext) {
    let f = open(cx, work);
    f.open_site(cx);
    let window = f.window();
    window.press(cx, "OK");
    choose_in_menu(cx, f.handle, "commit-profile", "Personal");
    assert_eq!(f.email(), None);
    window.type_in(cx, "commit-title", "One");
    window.click(cx, "commit-button");
    assert!(f.last().ends_with("first"), "{}", f.last());
    assert!(window.says(cx, "You are about to commit as Personal."));

    window.press(cx, "Use Work");
    assert_eq!(f.last(), "alice@work.example One");
    assert_eq!(f.email().unwrap(), "alice@work.example");

    std::fs::write(f.site().join("page"), "again\n").unwrap();
    git(&f.site(), &["add", "page"]);
    let view = cx.update(|cx| f.workspace.read(cx).active_repo().cloned());
    let view = view.unwrap();
    view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    view.update(cx, |view, cx| view.select_working(cx));
    choose_in_menu(cx, f.handle, "commit-profile", "Personal");
    window.type_in(cx, "commit-title", "Two");
    window.click(cx, "commit-button");
    window.press(cx, "Commit Anyway");
    assert_eq!(f.last(), "alice@home.example Two");
    assert!(f.settings().profile_confirmed.contains(&f.site()));
}

#[gpui_kit::test]
fn a_profile_is_made_in_the_settings(cx: &mut TestAppContext) {
    let f = open(cx, |_, _| {});
    let page = f.page(cx);
    let first = page.label(cx, ("profile", 0usize)).unwrap();
    assert_eq!(first, "Personal, alice@home.example ✓");
    page.click(cx, "profile-add");
    assert_eq!(page.label(cx, "profile-save"), None);
    page.type_in(cx, "profile-label", "Work");
    page.type_in(cx, "profile-email", "alice@work.example");
    page.click(cx, "profile-save");
    let settings = f.settings();
    let made = settings.profile(WORK).unwrap();
    assert_eq!(
        (&*made.label, &*made.name, &*made.email),
        ("Work", "Alice", "alice@work.example")
    );
    page.click(cx, "profile-attach");
    let folder = f.root.join("work");
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    assert_eq!(f.settings().profile(WORK).unwrap().folders, [folder]);

    // The repositories that have it follow its changes.
    f.open_site(cx);
    assert_eq!(f.email().unwrap(), "alice@work.example");
    let used = page.label(cx, ("profile", 1usize)).unwrap();
    assert_eq!(used, "Work, alice@work.example ✓");
    page.type_in(cx, "profile-email", "alice@new.example");
    page.click(cx, "profile-save");
    assert_eq!(f.email().unwrap(), "alice@new.example");

    page.click(cx, "profile-delete");
    assert!(page.label(cx, "profile-delete-ask").is_some());
    page.click(cx, "profile-delete-cancel");
    page.click(cx, "profile-delete");
    page.click(cx, "profile-delete-confirm");
    assert!(f.settings().profiles.is_empty());
    assert_eq!(f.email().unwrap(), "alice@new.example");
}

#[gpui_kit::test]
fn the_default_profile_leads_to_where_its_commits_are_signed(cx: &mut TestAppContext) {
    let f = open(cx, work);
    let page = f.page(cx);
    page.click(cx, ("profile", 1usize));
    assert_eq!(page.label(cx, "profile-git-signing"), None);
    page.click(cx, ("profile", 0usize));
    assert_eq!(page.label(cx, ("settings-signing", 0usize)), None);
    page.click(cx, "profile-git-signing");
    assert!(page.label(cx, ("settings-signing", 0usize)).is_some());
    assert_eq!(page.label(cx, ("settings-page", 2usize)).unwrap(), "Git ✓");
}

#[gpui_kit::test]
fn the_keys_of_a_profile_are_chosen_in_the_settings(cx: &mut TestAppContext) {
    let f = open(cx, work);
    let ssh = f.root.join("ssh");
    std::fs::write(ssh.join("id_work"), "-----BEGIN OPENSSH PRIVATE KEY-----\n").unwrap();
    std::fs::write(ssh.join("id_work.pub"), "ssh-ed25519 AAAA alice\n").unwrap();
    let page = f.page(cx);
    page.click(cx, ("profile", 1usize));
    choose_in_menu(cx, page.0, "profile-ssh", "id_work");
    choose_in_menu(cx, page.0, "profile-signing", "With this SSH key");
    let work = f.settings().profile(WORK).unwrap().clone();
    assert_eq!(work.ssh_key, Some(ssh.join("id_work")));
    assert_eq!(work.signing, ProfileSigning::Ssh);
    choose_in_menu(cx, page.0, "profile-ssh", "The usual one");
    let work = f.settings().profile(WORK).unwrap().clone();
    assert_eq!(
        (work.ssh_key, work.signing),
        (None, ProfileSigning::Nothing)
    );
}

#[gpui_kit::test]
fn a_clone_proposes_the_profile_of_its_folder(cx: &mut TestAppContext) {
    let f = open(cx, |settings, root| {
        work(settings, root);
        settings.clone_folder = Some(root.join("work"));
    });
    let window = f.window();
    let ask = |cx: &mut TestAppContext, name: &str| {
        cx.update_window(f.handle, |_, window, cx| {
            f.workspace.update(cx, |w, cx| w.ask_clone(window, cx))
        })
        .unwrap();
        cx.run_until_parked();
        window.type_in(cx, "clone-address", &f.site().display().to_string());
        window.type_in(cx, "clone-name", name);
    };
    ask(cx, "one");
    assert_eq!(window.label(cx, "clone-profile").unwrap(), "Work");
    assert!(window.label(cx, "clone-profile-why").is_some());
    window.click(cx, "prompt-confirm");
    let one = f.root.join("work/one");
    let chip = window.label(cx, "commit-profile");
    assert_eq!(f.settings().repo_profiles[&one], WORK, "{chip:?}");
    assert!(!window.says(cx, "Work profile"), "it was seen in the form");

    ask(cx, "two");
    choose_in_menu(cx, f.handle, "clone-profile", "Personal");
    assert_eq!(window.label(cx, "clone-profile-why"), None);
    window.click(cx, "prompt-confirm");
    let two = f.root.join("work/two");
    assert_eq!(f.settings().repo_profiles[&two], DEFAULT);
    let config = std::fs::read_to_string(two.join(".git/config")).unwrap();
    assert!(!config.contains("work.example"), "{config}");
}
