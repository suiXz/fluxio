//! Signing in to the services that host repositories, from the settings.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::open_test_window;
use fluxio_app::accounts::{self, Program, Programs, Proof};
use fluxio_app::settings::{Settings, SettingsDir};
use fluxio_app::ui::workspace::Workspace;
use fluxio_app::vault::{UsedVault, Vault};
use fluxio_core::Service;
use fluxio_testkit::ApiServer;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, App, AppContext, ElementId, Task, TestAppContext, Window};

/// The names and the secrets of a vault that lives as long as the test.
#[derive(Clone, Default)]
struct Drawer(Arc<Mutex<Vec<(String, String)>>>);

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

/// The settings on the page of the servers, and a service on this computer.
struct Fixture {
    dir: tempfile::TempDir,
    server: ApiServer,
    window: AnyWindowHandle,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings");
    cx.update(|cx| cx.set_global(SettingsDir(settings.clone())));
    cx.update(fluxio_app::ui::actions::bind_keys);
    open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let before = cx.windows();
    cx.update(fluxio_app::ui::settings_window::open_connections);
    cx.run_until_parked();
    let mut windows = cx.windows().into_iter();
    Fixture {
        dir,
        server: ApiServer::start(),
        window: windows.find(|window| !before.contains(window)).unwrap(),
    }
}

impl Fixture {
    fn act<R>(&self, cx: &mut TestAppContext, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let done = cx.update_window(self.window, |_, window, cx| {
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

    fn type_here(&self, cx: &mut TestAppContext, text: &str) {
        self.act(cx, |window, cx| window.input(text, cx));
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.act(cx, |window, cx| window.press(key, cx));
    }

    /// Opens the card, and says that `service` runs on the server of the test.
    fn start(&self, cx: &mut TestAppContext, service: Service) {
        self.click(cx, "settings-add-account");
        self.type_here(cx, &format!("{}/team/parser", self.server.address()));
        self.press(cx, "enter");
        self.click(cx, ("forge-kind", service as usize));
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
    }

    fn settings_file(&self) -> PathBuf {
        self.dir.path().join("settings/settings.json")
    }
}

fn install_vault(cx: &mut TestAppContext) -> Drawer {
    let drawer = Drawer::default();
    let used = UsedVault(Arc::new(drawer.clone()));
    cx.update(|cx| cx.set_global(used));
    drawer
}

const SIGN_OUT: (&str, usize) = ("settings-sign-out", 0);

#[gpui_kit::test]
fn a_token_signs_in_until_the_user_signs_out(cx: &mut TestAppContext) {
    let f = open(cx);
    let drawer = install_vault(cx);
    f.server.get("/api/v1/user", r#"{"login":"alice"}"#);
    f.start(cx, Service::Gitea);
    assert!(f.shows(cx, "forge-in-clear") && !f.shows(cx, "forge-email"));
    f.type_here(cx, " s3cret ");
    f.press(cx, "enter");
    assert_eq!(f.label(cx, "forge-done"), "Signed in as alice");
    assert!(f.label(cx, "forge-kept").starts_with("The system keeps"));
    assert_eq!(f.server.asked()[0].login, "Bearer s3cret");
    f.press(cx, "enter");
    assert!(!f.shows(cx, "prompt-title") && f.shows(cx, SIGN_OUT));

    // The settings know who, and only the vault knows the token.
    let home = f.server.address();
    let account = &f.settings().accounts[0];
    assert_eq!((&*account.name, &*account.home), ("alice", &*home));
    let written = std::fs::read_to_string(f.settings_file()).unwrap();
    assert!(!written.contains("s3cret"));

    // Another day, the vault gives it back.
    cx.update(accounts::forget_session);
    let mut later = cx.to_async();
    let asked = home.clone();
    let read = cx.spawn(async move |_| accounts::proof(&asked, &mut later).await);
    cx.run_until_parked();
    let read = cx.foreground_executor().block_test(read);
    assert!(read == Some(Proof::Token("s3cret".into())));

    f.click(cx, SIGN_OUT);
    assert!(!f.shows(cx, SIGN_OUT));
    assert!(drawer.0.lock().unwrap().is_empty() && f.settings().accounts.is_empty());
}

#[gpui_kit::test]
fn a_refused_token_can_be_typed_again(cx: &mut TestAppContext) {
    let f = open(cx);
    f.start(cx, Service::GitLab);
    // Nothing to send yet.
    f.click(cx, "forge-confirm");
    assert!(f.server.asked().is_empty());
    f.server.say("POST", "/api/graphql", "", 401, "", "");
    f.click(cx, "forge-token");
    f.type_here(cx, "wrong");
    f.press(cx, "enter");
    assert!(
        f.label(cx, "forge-failure")
            .starts_with("The token is refused.")
    );
    let known = r#"{"data":{"currentUser":{"username":"alice"}}}"#;
    f.server.post("/api/graphql", "", known);
    f.type_here(cx, "x");
    assert!(!f.shows(cx, "forge-failure"));
    f.click(cx, "forge-confirm");
    // Without a vault, nothing is promised, nor written.
    assert!(f.label(cx, "forge-kept").starts_with("The system cannot"));
    f.click(cx, "forge-close");
    assert!(f.shows(cx, SIGN_OUT) && f.settings().accounts.is_empty());
}

#[gpui_kit::test]
fn the_browser_signs_in_where_fluxio_is_known(cx: &mut TestAppContext) {
    let f = open(cx);
    install_vault(cx);
    let server = f.server.address();
    let program = Program {
        service: Service::GitHub,
        server: server.clone(),
        id: "fluxio-id".into(),
    };
    cx.update(|cx| cx.set_global(Programs(vec![program])));
    let code = format!(
        r#"{{"device_code":"d","user_code":"WDJB-MJHT","verification_uri":"{server}/login/device","expires_in":900,"interval":5}}"#
    );
    f.server.post("/login/device/code", "fluxio-id", &code);
    let token = "/login/oauth/access_token";
    f.server
        .post(token, "", r#"{"error":"authorization_pending"}"#);
    f.start(cx, Service::GitHub);
    assert_eq!(f.label(cx, "forge-code"), "WDJB-MJHT");
    f.press(cx, "enter");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("WDJB-MJHT"));
    assert_eq!(cx.opened_url(), Some(format!("{server}/login/device")));

    let wait = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(6));
        cx.run_until_parked();
    };
    wait(cx);
    assert!(f.shows(cx, "forge-code"));
    f.server.post(token, "", r#"{"access_token":"gho_1"}"#);
    let known = r#"{"data":{"viewer":{"login":"alice"}}}"#;
    f.server.post("/api/graphql", "", known);
    wait(cx);
    assert_eq!(f.label(cx, "forge-done"), "Signed in as alice");
    assert_eq!(f.server.asked().last().unwrap().login, "Bearer gho_1");
}

#[gpui_kit::test]
fn a_closed_card_asks_nothing_more(cx: &mut TestAppContext) {
    let f = open(cx);
    let server = f.server.address();
    let program = Program {
        service: Service::GitLab,
        server: server.clone(),
        id: "fluxio-id".into(),
    };
    cx.update(|cx| cx.set_global(Programs(vec![program])));
    let code = format!(
        r#"{{"device_code":"d","user_code":"WDJB","verification_uri":"{server}/oauth/device","expires_in":300}}"#
    );
    f.server.post("/oauth/authorize_device", "", &code);
    f.server
        .post("/oauth/token", "", r#"{"error":"access_denied"}"#);
    f.start(cx, Service::GitLab);
    f.press(cx, "escape");
    assert!(!f.shows(cx, "prompt-title"));
    cx.executor().advance_clock(Duration::from_secs(20));
    cx.run_until_parked();
    assert_eq!(f.server.asked().len(), 1);

    f.start(cx, Service::GitLab);
    cx.executor().advance_clock(Duration::from_secs(20));
    cx.run_until_parked();
    assert!(
        f.label(cx, "forge-failure")
            .contains("refused in the browser")
    );
    f.click(cx, "forge-by-token");
    assert!(f.shows(cx, "forge-token"));
}

#[gpui_kit::test]
fn the_address_says_which_service_it_is(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "settings-add-account");
    f.type_here(cx, "nowhere");
    f.press(cx, "enter");
    assert!(f.shows(cx, "forge-failure"));
    f.press(cx, "escape");
    f.click(cx, "settings-add-account");
    f.type_here(cx, "git@bitbucket.org:team/parser.git");
    f.press(cx, "enter");
    assert_eq!(f.label(cx, "prompt-title"), "Sign in to bitbucket.org");
    assert!(f.shows(cx, "forge-email") && !f.shows(cx, "forge-in-clear"));
    f.press(cx, "escape");
    // Without a name there, a token does it for GitHub too.
    f.click(cx, "settings-add-account");
    f.click(cx, ("forge-known", Service::GitHub as usize));
    f.click(cx, "forge-token-page");
    let page = cx.opened_url().unwrap();
    assert!(page.starts_with("https://github.com/settings/personal-access-tokens/new?"));
}
