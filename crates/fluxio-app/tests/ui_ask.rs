//! What git asks, answered by the user on a card.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{git, open_test_window};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::settings::{Settings, SettingsDir};
use fluxio_app::ui::ask_card::Asker;
use fluxio_app::ui::connections::SshFolder;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::workspace::Workspace;
use fluxio_app::vault::{UsedVault, Vault};
use fluxio_git::actions::GitAction;
use fluxio_git::create::CloneRequest;
use fluxio_git::programs::{GitProgram, GitPrograms};
use fluxio_testkit::{WebServer, program, slashed};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, App, AppContext, ElementId, Entity, Task, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    server: WebServer,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// A window with the repositories `other` and `main`, which is shown. `main` follows `lib`, on a
/// server that lets only `me` in, with the password `token`.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    for name in ["lib", "other", "main"] {
        let folder = root.join(name);
        std::fs::create_dir(&folder).unwrap();
        git(&folder, &["init", "-q", "-b", "main"]);
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
    }
    let server = WebServer::start(&root, "me", "token");
    let settings = root.join("settings");
    cx.update(|cx| cx.set_global(SettingsDir(settings.clone())));
    cx.update(fluxio_app::ui::actions::bind_keys);
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    cx.update(|cx| cx.set_global(Asker(env!("CARGO_BIN_EXE_fluxio").into())));
    let f = Fixture {
        _dir: dir,
        root,
        server,
        handle,
        workspace,
    };
    f.follow(&f.server.address("lib"));
    f.use_git(cx, "git".into());
    for name in ["other", "main"] {
        let path = f.root.join(name);
        f.with_window(cx, |workspace, window, cx| {
            workspace.open_recent(&path, window, cx)
        });
    }
    f
}

impl Fixture {
    /// Makes `address` the remote of `main`.
    fn follow(&self, address: &str) {
        let main = self.root.join("main");
        git(&main, &["config", "remote.origin.url", address]);
        let all = "+refs/heads/*:refs/remotes/origin/*";
        git(&main, &["config", "remote.origin.fetch", all]);
    }

    fn use_git(&self, cx: &mut TestAppContext, path: PathBuf) {
        let version = "test".into();
        let programs = vec![GitProgram { path, version }];
        let find = Arc::new(move |_: Option<&Path>| GitPrograms {
            lfs: None,
            programs: programs.clone(),
            ..Default::default()
        });
        let check = Arc::new(|_: &Path| None);
        cx.update(|cx| cx.set_global(GitSearch { find, check }));
    }

    /// Makes git ask for a login for `server`, then write it in the file `told`.
    fn ask_for(&self, cx: &mut TestAppContext, server: &str) {
        let told = slashed(&self.root.join("told"));
        let script = format!(
            r#"for arg; do
  if [ "$arg" = fetch ]; then
    user=$("$SSH_ASKPASS" "Username for 'https://{server}': ") || exit 128
    secret=$("$SSH_ASKPASS" "Password for 'https://$user@{server}': ") || exit 128
    echo "<$user> <$secret>" > '{told}'
    exit 0
  fi
done
exec git "$@""#
        );
        self.use_git(cx, program(&self.root.join("git-that-asks"), &script));
    }

    /// Makes git ask `question` during a fetch or a commit, then write the answer in `told`.
    fn ask_text(&self, cx: &mut TestAppContext, question: &str) {
        let asked = self.root.join("question");
        std::fs::write(&asked, question).unwrap();
        let (asked, told) = (slashed(&asked), slashed(&self.root.join("told")));
        let script = format!(
            r#"for arg; do
  if [ "$arg" = fetch ] || [ "$arg" = commit ]; then
    said=$("$SSH_ASKPASS" "$(cat '{asked}')") || {{ echo refused >&2; exit 128; }}
    echo "<$said>" > '{told}'
    exit 0
  fi
done
exec git "$@""#
        );
        self.use_git(cx, program(&self.root.join("git-that-asks"), &script));
    }

    /// Makes a fetch fail with these words.
    fn fail_with(&self, cx: &mut TestAppContext, words: &str) {
        let said = self.root.join("words");
        std::fs::write(&said, words).unwrap();
        let said = slashed(&said);
        let script = format!(
            r#"for arg; do
  if [ "$arg" = fetch ] || [ "$arg" = clone ]; then cat '{said}' >&2; exit 128; fi
done
exec git "$@""#
        );
        self.use_git(cx, program(&self.root.join("git-that-fails"), &script));
    }

    fn with_window<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> R,
    ) -> R {
        let done = cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            self.workspace.update(cx, |w, cx| act(w, window, cx))
        });
        cx.run_until_parked();
        done.unwrap()
    }

    fn view(&self, cx: &mut TestAppContext) -> Entity<RepoView> {
        cx.update(|cx| self.workspace.read(cx).active_repo().cloned())
            .expect("a repository is shown")
    }

    fn run(&self, cx: &mut TestAppContext, action: GitAction) {
        let view = self.view(cx);
        view.update(cx, |view, cx| view.run_action(action, cx));
        cx.run_until_parked();
    }

    fn fetch(&self, cx: &mut TestAppContext) {
        self.run(cx, GitAction::Fetch { remote: None });
    }

    fn clone(&self, cx: &mut TestAppContext, address: String) {
        let request = CloneRequest {
            address,
            folder: self.root.join("copy"),
            submodules: false,
            scope: Default::default(),
            without_folders: false,
            profile: None,
        };
        self.with_window(cx, |workspace, window, cx| {
            workspace.start_clone(request, window, cx)
        });
    }

    fn show(&self, cx: &mut TestAppContext, tab: usize) {
        self.with_window(cx, |workspace, window, cx| {
            workspace.show_tab(tab, window, cx)
        });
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

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Types where the keyboard is.
    fn type_here(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Fills the card from the keyboard alone.
    fn answer(&self, cx: &mut TestAppContext, user: &str, secret: &str) {
        self.type_here(cx, user);
        self.press(cx, "enter");
        self.type_here(cx, secret);
        self.press(cx, "enter");
    }

    fn is_asked(&self, cx: &mut TestAppContext) -> bool {
        self.shows(cx, "ask-confirm")
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.root.join("settings"))
    }

    fn told(&self) -> String {
        let told = std::fs::read_to_string(self.root.join("told"));
        told.unwrap_or_default().trim_end().to_owned()
    }
}

/// A vault that lives as long as the test.
#[derive(Clone, Default)]
struct Drawer(Arc<Mutex<Vec<(String, String)>>>);

impl Drawer {
    /// What is kept, once this vault is the one in use.
    fn install(cx: &mut TestAppContext) -> Self {
        let drawer = Self::default();
        let used = UsedVault(Arc::new(drawer.clone()));
        cx.update(|cx| cx.set_global(used));
        drawer
    }

    fn secrets(&self) -> Vec<String> {
        let kept = self.0.lock().unwrap();
        kept.iter().map(|(_, secret)| secret.clone()).collect()
    }

    fn change_all(&self, secret: &str) {
        for (_, kept) in self.0.lock().unwrap().iter_mut() {
            *kept = secret.to_owned();
        }
    }
}

impl Vault for Drawer {
    fn is_there(&self, _: &App) -> Task<bool> {
        Task::ready(true)
    }

    fn read(&self, name: &str, _: &App) -> Task<Option<String>> {
        let kept = self.0.lock().unwrap();
        let found = kept.iter().find(|(known, _)| known == name);
        Task::ready(found.map(|(_, secret)| secret.clone()))
    }

    fn write(&self, name: &str, secret: &str, _: &App) -> Task<bool> {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|(known, _)| known != name);
        kept.push((name.to_owned(), secret.to_owned()));
        Task::ready(true)
    }

    fn remove(&self, name: &str, _: &App) -> Task<()> {
        self.0.lock().unwrap().retain(|(known, _)| known != name);
        Task::ready(())
    }
}

/// As when Fluxio is closed, then opened again.
fn forget_the_session(cx: &mut TestAppContext) {
    cx.update(fluxio_app::keeping::forget_session);
}

fn title(id: usize) -> (&'static str, usize) {
    ("notification-title", id)
}

fn text(id: usize) -> (&'static str, usize) {
    ("notification-text", id)
}

#[gpui_kit::test]
fn a_fetch_goes_on_once_the_login_is_typed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    let name = f.server.name().replace("http://", "");
    assert_eq!(f.label(cx, "prompt-title"), format!("Sign in to {name}"));
    let purpose = "For the fetch of origin.";
    assert_eq!(f.label(cx, "ask-purpose"), purpose);
    assert_eq!(f.label(cx, "ask-secret"), "Password or token");
    // The address of the test starts with `http://`.
    assert!(f.shows(cx, "ask-in-clear") && !f.shows(cx, "ask-make-token"));
    // Nothing to send yet.
    f.click(cx, "ask-confirm");
    assert!(f.is_asked(cx));
    f.answer(cx, "me", "token");
    assert!(!f.is_asked(cx));
    assert_eq!(f.label(cx, title(0)), "Fetch done");
    assert_eq!(f.server.logins_tried(), 1);
}

#[gpui_kit::test]
fn a_refused_login_is_said_and_its_name_is_kept(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    assert!(!f.shows(cx, "ask-refused"));
    f.answer(cx, "me", "wrong");
    let name = f.server.name().replace("http://", "");
    let refused = format!("{name} refused this user name, or what goes with it.");
    assert_eq!(f.label(cx, "ask-refused"), refused);
    // The keyboard is in the only field to fill.
    f.type_here(cx, "token");
    f.click(cx, "ask-confirm");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
}

#[gpui_kit::test]
fn giving_up_stops_without_an_error(cx: &mut TestAppContext) {
    let f = open(cx);
    for by_key in [true, false] {
        f.fetch(cx);
        assert!(f.is_asked(cx));
        match by_key {
            true => f.press(cx, "escape"),
            false => f.click(cx, "ask-cancel"),
        }
        assert!(!f.is_asked(cx) && !f.shows(cx, title(0)));
    }
    assert_eq!(f.server.logins_tried(), 0);
}

#[gpui_kit::test]
fn the_view_under_the_card_does_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    f.press(cx, "secondary-f");
    f.press(cx, "secondary-p");
    assert!(!f.shows(cx, "palette") && !f.shows(cx, "search-bar"));
    // The keyboard has not left the card, and goes back where it was.
    f.press(cx, "escape");
    assert!(!f.is_asked(cx));
    f.press(cx, "secondary-p");
    assert!(f.shows(cx, "palette"));
}

#[gpui_kit::test]
fn a_question_comes_under_the_palette_then_takes_the_keyboard(cx: &mut TestAppContext) {
    let f = open(cx);
    let view = f.view(cx);
    f.with_window(cx, |_, window, cx| {
        let open = fluxio_app::ui::actions::TogglePalette;
        window.dispatch_action(Box::new(open), cx);
    });
    assert!(f.shows(cx, "palette"));
    view.update(cx, |view, cx| {
        view.run_action(GitAction::Fetch { remote: None }, cx)
    });
    cx.run_until_parked();
    // Still typed in the palette.
    f.type_here(cx, "zz");
    f.press(cx, "escape");
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
}

#[gpui_kit::test]
fn a_secret_shows_only_when_asked(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    assert_eq!(f.label(cx, "ask-eye"), "Show what is typed");
    f.click(cx, "ask-eye");
    assert_eq!(f.label(cx, "ask-eye"), "Hide what is typed");
}

#[gpui_kit::test]
fn a_tab_out_of_sight_says_that_it_waits(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    // The tab on screen shows the question itself.
    assert!(!f.shows(cx, ("tab-asks", 1usize)));
    f.show(cx, 0);
    assert!(f.shows(cx, ("tab-asks", 1usize)) && !f.is_asked(cx));
    f.show(cx, 1);
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
    f.show(cx, 0);
    assert!(!f.shows(cx, ("tab-asks", 1usize)));
}

#[gpui_kit::test]
fn a_question_nobody_waits_for_leaves(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    let view = f.view(cx);
    view.update(cx, |view, _| view.stop_network());
    // Git takes a moment to stop, and the card looks from time to time.
    for _ in 0..100 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if !f.is_asked(cx) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!f.is_asked(cx) && !f.shows(cx, title(0)));
}

#[gpui_kit::test]
fn a_known_site_wants_a_token_and_says_where_to_get_it(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_for(cx, "github.com");
    f.fetch(cx);
    assert_eq!(f.label(cx, "prompt-title"), "Sign in to github.com");
    assert_eq!(f.label(cx, "ask-secret"), "Access token");
    assert!(!f.shows(cx, "ask-in-clear"));
    f.click(cx, "ask-make-token");
    let opened = cx.opened_url().unwrap();
    assert!(
        opened.starts_with("https://github.com/settings/personal-access-tokens/new?"),
        "{opened}"
    );
    // A space is often copied with a token.
    f.answer(cx, "me", " a-token ");
    assert_eq!(f.told(), "<me> <a-token>");
}

#[gpui_kit::test]
fn a_password_is_sent_as_it_is_typed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_for(cx, "github.company.test");
    f.fetch(cx);
    assert_eq!(f.label(cx, "ask-secret"), "Password or token");
    f.answer(cx, "me", "é 'a\" ");
    assert_eq!(f.told(), "<me> <é 'a\" >");
}

#[gpui_kit::test]
fn a_login_without_the_right_can_be_changed(cx: &mut TestAppContext) {
    let f = open(cx);
    f.server.refuse(Some(403));
    f.fetch(cx);
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(0)), "The fetch failed");
    let why = f.label(cx, text(0));
    assert!(why.starts_with("me "), "{why}");
    // The words of git stay at hand.
    assert!(!f.shows(cx, ("notification-message", 0usize)));
    f.click(cx, ("notification-details", 0usize));
    let said = f.label(cx, ("notification-message", 0usize));
    assert!(said.contains("403"), "{said}");
    f.server.refuse(None);
    f.click(cx, ("notification-login", 0usize));
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(1)), "Fetch done");
    assert!(!f.shows(cx, title(0)));
}

#[gpui_kit::test]
fn a_login_written_in_the_address_is_changed_there(cx: &mut TestAppContext) {
    let f = open(cx);
    let address = f.server.address("lib").replace("//", "//me:old@");
    f.follow(&address);
    let view = f.view(cx);
    view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    f.fetch(cx);
    assert!(!f.is_asked(cx));
    let why = f.label(cx, text(0));
    let end = "the address is what to change.";
    assert!(why.ends_with(end) && !why.contains("old"), "{why}");
    assert!(!f.shows(cx, ("notification-login", 0usize)));
}

#[gpui_kit::test]
fn a_server_that_is_silent_can_be_tried_again(cx: &mut TestAppContext) {
    let f = open(cx);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let place = listener.local_addr().unwrap();
    // Nobody listens there any more.
    drop(listener);
    f.follow(&format!("http://{place}/lib"));
    f.fetch(cx);
    let why = f.label(cx, text(0));
    assert!(why.starts_with(&place.to_string()), "{why}");
    f.follow(&f.server.address("lib"));
    f.click(cx, ("notification-retry", 0usize));
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(1)), "Fetch done");
}

#[gpui_kit::test]
fn a_clone_asks_in_its_own_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.clone(cx, f.server.address("lib"));
    assert_eq!(f.label(cx, "ask-purpose"), "For the clone of copy.");
    f.show(cx, 0);
    assert!(f.shows(cx, ("tab-asks", 2usize)) && !f.is_asked(cx));
    f.show(cx, 2);
    f.answer(cx, "me", "token");
    f.view(cx);
    assert!(f.root.join("copy/.git").exists() && !f.is_asked(cx));
}

#[gpui_kit::test]
fn a_clone_without_an_answer_leaves_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.clone(cx, f.server.address("lib"));
    f.press(cx, "escape");
    assert!(!f.root.join("copy").exists());
    let clone = cx.update(|cx| f.workspace.read(cx).active_clone().cloned());
    assert!(clone.is_none());
}

#[gpui_kit::test]
fn whether_to_leave_a_clone_is_asked_before_its_login(cx: &mut TestAppContext) {
    let f = open(cx);
    f.clone(cx, f.server.address("lib"));
    f.click(cx, ("tab-close", 2usize));
    assert!(f.shows(cx, "clone-stay") && !f.is_asked(cx));
    f.click(cx, "clone-stay");
    f.answer(cx, "me", "token");
    assert!(f.root.join("copy/.git").exists());
}

#[gpui_kit::test]
fn a_clone_can_be_tried_with_another_login(cx: &mut TestAppContext) {
    let f = open(cx);
    f.server.refuse(Some(404));
    f.clone(cx, f.server.address("lib"));
    f.answer(cx, "me", "token");
    let why = f.label(cx, "clone-explained");
    assert!(why.contains(" me "), "{why}");
    f.server.refuse(None);
    f.click(cx, "clone-login");
    f.answer(cx, "me", "token");
    assert!(f.root.join("copy/.git").exists());
}

/// What SSH says of a server never seen.
fn new_server(name: &str, fingerprint: &str) -> String {
    format!(
        "The authenticity of host '{name} (192.0.2.1)' can't be established.\n\
         ED25519 key fingerprint is {fingerprint}.\n\
         Are you sure you want to continue connecting (yes/no/[fingerprint])? "
    )
}

const GITHUB: &str = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";

#[gpui_kit::test]
fn a_passphrase_is_asked_for_its_key(cx: &mut TestAppContext) {
    let f = open(cx);
    // As the SSH of Git for Windows names it.
    f.ask_text(cx, "Enter passphrase for key '/c/Users/me/.ssh/id_test': ");
    f.fetch(cx);
    assert_eq!(f.label(cx, "prompt-title"), "Passphrase of your SSH key");
    let purpose = "Key id_test, for the fetch of origin.";
    assert_eq!(f.label(cx, "ask-purpose"), purpose);
    assert!(!f.shows(cx, "ask-user") && !f.shows(cx, "ask-make-token"));
    f.type_here(cx, " open sésame ");
    f.press(cx, "enter");
    assert_eq!(f.told(), "< open sésame >");
}

#[gpui_kit::test]
fn a_password_is_asked_for_its_account(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, "git@example.test's password: ");
    f.fetch(cx);
    assert_eq!(f.label(cx, "prompt-title"), "Password of git@example.test");
    f.type_here(cx, "secret");
    f.click(cx, "ask-confirm");
    assert_eq!(f.told(), "<secret>");
}

#[gpui_kit::test]
fn a_known_site_is_trusted_from_its_fingerprint(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, &new_server("github.com", GITHUB));
    f.fetch(cx);
    let title = "First connection to github.com";
    assert_eq!(f.label(cx, "prompt-title"), title);
    assert_eq!(f.label(cx, "ask-code"), GITHUB);
    let note = f.label(cx, ("ask-note", 0usize));
    assert!(note.ends_with("published by GitHub."), "{note}");
    f.press(cx, "enter");
    assert_eq!(f.told(), "<yes>");
}

#[gpui_kit::test]
fn an_unknown_server_is_not_trusted_in_passing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, &new_server("example.test", "SHA256:abc"));
    f.fetch(cx);
    f.click(cx, "copy-code");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("SHA256:abc"));
    f.press(cx, "enter");
    assert!(f.is_asked(cx));
    f.click(cx, "ask-confirm");
    assert_eq!(f.told(), "<yes>");
}

#[gpui_kit::test]
fn a_false_site_cannot_be_trusted(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, &new_server("github.com", "SHA256:abc"));
    f.fetch(cx);
    assert!(f.shows(cx, "ask-code") && !f.is_asked(cx));
    f.press(cx, "enter");
    assert!(f.shows(cx, "ask-code"));
    f.click(cx, "ask-cancel");
    assert!(!f.shows(cx, "ask-code") && f.told().is_empty());
}

#[gpui_kit::test]
fn a_code_is_asked_in_the_words_of_the_server(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, "(git@example.test) Verification code:");
    f.fetch(cx);
    assert_eq!(f.label(cx, "prompt-title"), "example.test asks");
    assert_eq!(f.label(cx, "ask-code"), "Verification code:");
    f.type_here(cx, "123456");
    f.press(cx, "enter");
    assert_eq!(f.told(), "<123456>");
}

#[gpui_kit::test]
fn a_commit_given_up_changes_nothing_and_says_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask_text(cx, "Enter passphrase: ");
    let message = "signed".to_owned();
    f.run(cx, GitAction::Commit { message });
    assert_eq!(f.label(cx, "ask-purpose"), "To sign the commit.");
    f.press(cx, "escape");
    assert!(!f.is_asked(cx) && !f.shows(cx, title(0)));
}

#[gpui_kit::test]
fn a_commit_that_cannot_be_signed_can_do_without(cx: &mut TestAppContext) {
    let f = open(cx);
    let main = f.root.join("main");
    for (key, value) in [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "true"),
        ("gpg.format", "ssh"),
        ("user.signingKey", "/nowhere/id_test.pub"),
    ] {
        git(&main, &["config", key, value]);
    }
    std::fs::write(main.join("a.txt"), "a\n").unwrap();
    git(&main, &["add", "-A"]);
    let message = "without".to_owned();
    f.run(cx, GitAction::Commit { message });
    let said = "The signing key /nowhere/id_test.pub cannot be found. Choose another one.";
    assert_eq!(f.label(cx, text(0)), said);
    assert!(f.shows(cx, ("notification-signing", 0usize)));
    let button = ("notification-unsigned", 0usize);
    assert_eq!(f.label(cx, button), "Commit without a signature");
    f.click(cx, button);
    assert_eq!(git(&main, &["log", "-1", "--format=%s"]).trim(), "without");
}

#[gpui_kit::test]
fn a_server_whose_key_has_changed_says_what_to_do(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fail_with(
        cx,
        "Host key for [example.test]:2222 has changed and you have requested strict checking.\n\
         Host key verification failed.\n",
    );
    f.fetch(cx);
    let command = "ssh-keygen -R \"[example.test]:2222\"";
    assert_eq!(f.label(cx, "forget-key"), command);
    assert!(f.shows(cx, ("notification-retry", 0usize)));
    f.clone(cx, "git@example.test:a.git".into());
    assert_eq!(f.label(cx, "forget-key"), command);
}

#[gpui_kit::test]
fn a_login_that_worked_is_not_asked_again(cx: &mut TestAppContext) {
    let f = open(cx);
    f.fetch(cx);
    // Without a vault, nothing is promised.
    assert!(!f.shows(cx, "ask-keep"));
    f.answer(cx, "me", "token");
    let lib = f.root.join("lib");
    git(&lib, &["tag", "since-then"]);
    f.fetch(cx);
    assert!(!f.is_asked(cx));
    git(&f.root.join("main"), &["rev-parse", "since-then"]);
    assert!(f.settings().kept_logins.is_empty());
}

#[gpui_kit::test]
fn a_login_is_kept_for_another_day_if_the_user_wants(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    f.fetch(cx);
    assert!(f.label(cx, "ask-keep").ends_with('✓'));
    f.answer(cx, "me", "wrong");
    // Refused: neither kept, nor tried again.
    assert!(f.is_asked(cx) && drawer.secrets().is_empty());
    f.type_here(cx, "token");
    f.press(cx, "enter");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
    assert_eq!(drawer.secrets(), ["token"]);
    assert_eq!(f.settings().kept_logins.len(), 1);
    let written = std::fs::read_to_string(f.root.join("settings/settings.json")).unwrap();
    assert!(written.contains("\"me\"") && !written.contains("token"));

    // Another day, the vault alone knows it.
    forget_the_session(cx);
    f.fetch(cx);
    assert!(!f.is_asked(cx));

    // The server does not want it any more.
    forget_the_session(cx);
    drawer.change_all("old");
    f.fetch(cx);
    assert!(f.shows(cx, "ask-refused"));
    assert!(drawer.secrets().is_empty() && f.settings().kept_logins.is_empty());
}

#[gpui_kit::test]
fn what_the_user_does_not_want_kept_is_not(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    f.fetch(cx);
    f.click(cx, "ask-keep");
    assert!(!f.label(cx, "ask-keep").ends_with('✓'));
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
    assert!(drawer.secrets().is_empty() && f.settings().kept_logins.is_empty());
    // The choice is there the next time.
    forget_the_session(cx);
    f.fetch(cx);
    assert!(f.is_asked(cx) && !f.label(cx, "ask-keep").ends_with('✓'));
}

#[gpui_kit::test]
fn what_git_keeps_itself_is_left_to_it(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    // One that knows nothing yet.
    let helper = ["config", "credential.helper", "!true"];
    git(&f.root.join("main"), &helper);
    f.fetch(cx);
    assert!(f.shows(cx, "ask-kept-by-git") && !f.shows(cx, "ask-keep"));
    f.answer(cx, "me", "token");
    assert_eq!(f.label(cx, title(0)), "Fetch done");
    assert!(drawer.secrets().is_empty());
}

#[gpui_kit::test]
fn a_passphrase_is_kept_but_never_a_code(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    f.ask_text(cx, "Enter passphrase for key '/home/me/.ssh/id_test': ");
    f.fetch(cx);
    f.type_here(cx, "open");
    f.press(cx, "enter");
    assert_eq!(drawer.secrets(), ["open"]);
    f.fetch(cx);
    assert!(!f.is_asked(cx) && f.told() == "<open>");

    f.ask_text(cx, "Verification code: ");
    for _ in 0..2 {
        f.fetch(cx);
        assert!(f.is_asked(cx) && !f.shows(cx, "ask-keep"));
        f.type_here(cx, "123456");
        f.press(cx, "enter");
    }
    assert_eq!(drawer.secrets(), ["open"]);
}

#[gpui_kit::test]
fn another_login_is_asked_in_place_of_the_kept_one(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    f.fetch(cx);
    f.answer(cx, "me", "token");
    f.server.refuse(Some(403));
    f.fetch(cx);
    let failed = (0..3usize).find(|id| f.shows(cx, ("notification-login", *id)));
    f.server.refuse(None);
    f.click(cx, ("notification-login", failed.unwrap()));
    assert!(f.is_asked(cx) && drawer.secrets().is_empty());
}

#[gpui_kit::test]
fn the_settings_list_what_is_kept_and_forget_it(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = Drawer::install(cx);
    f.fetch(cx);
    f.answer(cx, "me", "token");
    let settings = f.connections(cx);
    assert!(settings.shows(cx, FORGET));
    settings.click(cx, FORGET);
    assert!(!settings.shows(cx, FORGET));
    assert!(drawer.secrets().is_empty() && f.settings().kept_logins.is_empty());
    f.fetch(cx);
    assert!(f.is_asked(cx));
}

const FORGET: (&str, usize) = ("settings-forget", 0);

/// The settings, on the page of the servers.
struct SettingsWindow(AnyWindowHandle);

impl Fixture {
    fn connections(&self, cx: &mut TestAppContext) -> SettingsWindow {
        let folder = SshFolder(self.root.join("my home/.ssh"));
        cx.update(|cx| cx.set_global(folder));
        let before = cx.windows();
        cx.update(fluxio_app::ui::settings_window::open_connections);
        cx.run_until_parked();
        SettingsWindow::after(&before, cx)
    }
}

impl SettingsWindow {
    /// The window that was not there before.
    fn after(before: &[AnyWindowHandle], cx: &mut TestAppContext) -> Self {
        let mut windows = cx.windows().into_iter();
        Self(windows.find(|window| !before.contains(window)).unwrap())
    }

    fn act<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut App) -> R,
    ) -> R {
        let done = cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        done.unwrap()
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        self.act(cx, |window, _| window.try_find(id).is_some())
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> String {
        self.act(cx, |window, _| {
            window.find(id).label().unwrap_or_default().to_owned()
        })
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.act(cx, |window, cx| window.click(id, cx));
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.act(cx, |window, cx| window.press(key, cx));
    }

    fn type_here(&self, cx: &mut TestAppContext, text: &str) {
        self.act(cx, |window, cx| window.input(text, cx));
    }
}

fn copied(cx: &mut TestAppContext) -> String {
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    copied.unwrap_or_default()
}

#[gpui_kit::test]
fn a_key_is_made_from_the_settings(cx: &mut TestAppContext) {
    let f = open(cx);
    let settings = f.connections(cx);
    settings.click(cx, "settings-make-key");
    assert!(settings.shows(cx, "key-unprotected") && !settings.shows(cx, "key-again"));
    settings.type_here(cx, "me@example.test");
    settings.press(cx, "enter");
    settings.type_here(cx, "open sésame");
    assert!(!settings.shows(cx, "key-unprotected"));
    settings.press(cx, "enter");
    settings.type_here(cx, "open");
    // Nothing is made as long as they differ.
    settings.press(cx, "enter");
    assert!(settings.shows(cx, "key-differ"));
    settings.type_here(cx, " sésame");
    settings.press(cx, "enter");

    let public = settings.label(cx, "key-public");
    assert!(public.starts_with("ssh-ed25519 ") && public.ends_with(" me@example.test"));
    let file = f.root.join("my home/.ssh/id_ed25519.pub");
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), public);
    settings.click(cx, "key-copy");
    assert_eq!(settings.label(cx, "key-copy"), "Copied");
    assert_eq!(copied(cx), public);
    settings.press(cx, "enter");
    assert!(!settings.shows(cx, "prompt-title"));

    // It is in the list, and there is no way to make it again.
    let copy = ("settings-copy-key", 0usize);
    assert!(settings.shows(cx, copy) && !settings.shows(cx, ("settings-copy-key", 1usize)));
    settings.click(cx, copy);
    assert_eq!(copied(cx), public);
    assert!(!settings.shows(cx, "settings-make-key"));
}

#[gpui_kit::test]
fn making_a_key_can_be_given_up(cx: &mut TestAppContext) {
    let f = open(cx);
    let settings = f.connections(cx);
    for by_key in [true, false] {
        settings.click(cx, "settings-make-key");
        match by_key {
            true => settings.press(cx, "escape"),
            false => settings.click(cx, "key-cancel"),
        }
        assert!(!settings.shows(cx, "prompt-title"));
    }
    assert!(!f.root.join("my home").exists());
}

#[gpui_kit::test]
fn a_key_that_cannot_be_made_says_why(cx: &mut TestAppContext) {
    let f = open(cx);
    let settings = f.connections(cx);
    std::fs::write(f.root.join("my home"), "a file in the way").unwrap();
    settings.click(cx, "settings-make-key");
    settings.click(cx, "key-confirm");
    let said = settings.label(cx, "key-failure");
    assert!(said.starts_with("The key was not created.\n"), "{said}");
    assert!(settings.shows(cx, "key-confirm"));
}

#[gpui_kit::test]
fn a_server_that_knows_no_key_leads_to_them(cx: &mut TestAppContext) {
    let f = open(cx);
    cx.update(|cx| cx.set_global(SshFolder(f.root.join("none"))));
    f.follow("git@example.test:lib");
    f.fail_with(cx, "git@example.test: Permission denied (publickey).");
    f.fetch(cx);
    let before = cx.windows();
    f.click(cx, ("notification-keys", 0usize));
    let settings = SettingsWindow::after(&before, cx);
    assert!(settings.shows(cx, "settings-make-key"));
    // What failed stays there, to come back to.
    assert!(f.shows(cx, title(0)));

    f.clone(cx, "git@example.test:lib".into());
    assert!(f.shows(cx, "clone-keys"));
}
