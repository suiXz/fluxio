//! The pull requests of a repository: in the left panel, on the graph and on the right.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::vault::Drawer;
use common::{git, make_demo, open_repo};
use fluxio_app::accounts::{Account, Program, Programs};
use fluxio_app::settings::{Settings, change_settings};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::{CommitId, Service};
use fluxio_testkit::ApiServer;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, App, AppContext, ElementId, Entity, TestAppContext, Window};

struct Fixture {
    _dir: tempfile::TempDir,
    server: ApiServer,
    settings: PathBuf,
    drawer: Drawer,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
    /// The last commit of `origin/feature/export`.
    export: String,
    /// The last one of `feature/login`, the same on the server.
    login: String,
}

/// The demo repository with `feature/login` pushed, as if it came from a service on this computer; `proof` signs in to it.
fn open(
    cx: &mut TestAppContext,
    account: Option<(Service, &str)>,
    prepare: impl FnOnce(&ApiServer, &str),
) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let export = git(&demo, &["rev-parse", "origin/feature/export"]);
    let export = export.trim().to_owned();
    let server = ApiServer::start();
    let address = format!("{}/team/parser.git", server.address());
    git(&demo, &["remote", "set-url", "origin", &address]);
    let pushed = "refs/remotes/origin/feature/login";
    git(&demo, &["update-ref", pushed, "feature/login"]);
    let login = git(&demo, &["rev-parse", "feature/login"]);
    let login = login.trim().to_owned();
    let settings = dir.path().join("settings");
    let drawer = Drawer::install(cx);
    if let Some((service, proof)) = account {
        let home = server.address();
        let secret = (format!("account {home}"), proof.to_owned());
        drawer.0.lock().unwrap().push(secret);
        let account = Account {
            home,
            service: service.code().into(),
            name: "alice".into(),
        };
        cx.update(|cx| change_settings(&settings, |kept| kept.accounts.push(account), cx));
    }
    prepare(&server, &export);
    let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &settings);
    Fixture {
        _dir: dir,
        server,
        settings,
        drawer,
        handle,
        view,
        export,
        login,
    }
}

impl Fixture {
    fn act<R>(&self, cx: &mut TestAppContext, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let done = cx.update_window(self.handle, |_, window, cx| {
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

    fn wait(&self, cx: &mut TestAppContext, seconds: u64) {
        cx.executor().advance_clock(Duration::from_secs(seconds));
        cx.run_until_parked();
    }

    fn row(&self, cx: &mut TestAppContext, commit: &str) -> usize {
        self.view.read_with(cx, |view, _| {
            let id = CommitId::new(commit);
            view.snapshot().unwrap().row_of(&id).unwrap()
        })
    }

    /// What the graph says of the pull request of `origin/feature/export`.
    fn mark(&self, cx: &mut TestAppContext) -> String {
        let row = self.row(cx, &self.export);
        self.label(cx, ("label-pull", row))
    }
}

fn pull(number: u64) -> ElementId {
    ElementId::Name(format!("pull:{number}").into())
}

const TOKEN: &str = r#"{"token":"s3cret"}"#;

/// A list of GitHub: one of bruno on `feature/export`, at `commit`, then one of alice from a fork.
fn github_list(commit: &str, state: &str) -> String {
    let node = |number: u64,
                title: &str,
                author: &str,
                repo: &str,
                branch: &str,
                commit: &str,
                state: &str| {
        format!(
            r#"{{"number":{number},"title":"{title}","isDraft":false,"url":"https://github.com/team/parser/pull/{number}","author":{{"login":"{author}"}},"headRefName":"{branch}","headRefOid":"{commit}","baseRefName":"main","headRepository":{{"nameWithOwner":"{repo}"}},"commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"state":"{state}"}}}}}}]}}}}"#
        )
    };
    let fork = "4141414141414141414141414141414141414141";
    let nodes = [
        node(
            42,
            "Export as CSV",
            "bruno",
            "team/parser",
            "feature/export",
            commit,
            state,
        ),
        node(
            41,
            "Sort reports",
            "alice",
            "alice/parser",
            "main",
            fork,
            "SUCCESS",
        ),
    ];
    format!(
        r#"{{"data":{{"repository":{{"pullRequests":{{"totalCount":2,"nodes":[{}]}}}}}}}}"#,
        nodes.join(",")
    )
}

const CHECKS: &str = r#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[
{"name":"Tests","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://github.com/team/parser/runs/1"},
{"name":"Lint","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"javascript:alert(1)"}]}}}}]}}}}}"#;

#[gpui_kit::test]
fn nothing_is_asked_until_the_user_signs_in(cx: &mut TestAppContext) {
    let f = open(cx, None, |_, _| {});
    f.wait(cx, 120);
    assert!(
        f.label(cx, "pulls-sign-in")
            .starts_with("Sign in to 127.0.0.1")
    );
    assert!(!f.shows(cx, "section:Pulls") && f.server.asked().is_empty());

    let server = &f.server;
    server.get("/api/v1/user", r#"{"login":"alice"}"#);
    let list = "/api/v1/repos/team/parser/pulls";
    server.say("GET", list, "", 200, "X-Total-Count: 0", "[]");
    f.click(cx, "pulls-sign-in");
    f.click(cx, ("forge-kind", Service::Gitea as usize));
    f.act(cx, |window, cx| window.input("s3cret", cx));
    f.click(cx, "forge-confirm");
    f.click(cx, "forge-close");
    assert!(f.shows(cx, "section:Pulls") && f.shows(cx, "pulls-none"));
    assert!(!f.shows(cx, "pulls-sign-in"));

    // Signed out, nothing is left of it.
    let home = server.address();
    cx.update(|cx| fluxio_app::accounts::remove(&home, cx));
    cx.run_until_parked();
    assert!(f.shows(cx, "pulls-sign-in") && !f.shows(cx, "section:Pulls"));
}

#[gpui_kit::test]
fn a_branch_shows_its_pull_request_everywhere(cx: &mut TestAppContext) {
    let f = open(cx, Some((Service::GitHub, TOKEN)), |server, export| {
        let list = github_list(export, "FAILURE");
        server.post("/api/graphql", "pullRequests", &list);
        server.post("/api/graphql", "contexts", CHECKS);
    });
    assert_eq!(f.label(cx, "section:Pulls"), "Pull requests 2");
    assert_eq!(
        f.label(cx, pull(42)),
        "#42 Export as CSV\nbruno\nChecks failed"
    );
    // The one of the user comes first.
    let first = f.act(cx, |window, _| {
        window.find(pull(41)).bounds().top() < window.find(pull(42)).bounds().top()
    });
    assert!(first);
    assert_eq!(f.mark(cx), "#42 Export as CSV\nChecks failed");
    assert_eq!(f.server.asked().len(), 1);

    f.click(cx, pull(42));
    assert_eq!(f.label(cx, "pull-title"), "Export as CSV");
    assert_eq!(f.label(cx, "pull-branches"), "feature/export → main");
    assert_eq!(f.label(cx, "pull-checks"), "1 of 2 passed");
    // What failed comes first, and only a page of the web opens.
    assert_eq!(f.label(cx, ("pull-check", 0usize)), "Lint, Checks failed");
    f.click(cx, ("pull-check", 0usize));
    assert_eq!(cx.opened_url(), None);
    f.click(cx, ("pull-check", 1usize));
    let page = "https://github.com/team/parser/runs/1";
    assert_eq!(cx.opened_url().as_deref(), Some(page));
    let (chosen, tip) = f.view.read_with(cx, |view, _| {
        let id = CommitId::new(f.export.clone());
        (view.selected_row(), view.snapshot().unwrap().row_of(&id))
    });
    assert!(chosen.is_some() && chosen == tip);

    f.click(cx, pull(41));
    assert_eq!(f.label(cx, "pull-branches"), "alice/parser:main → main");
    f.click(cx, "pull-close");
    assert!(!f.shows(cx, "pull-title"));

    // So does a look at anything else, even at the commit already selected.
    f.click(cx, pull(42));
    f.click(cx, ("commit-row", tip.unwrap()));
    assert!(!f.shows(cx, "pull-title"));
}

#[gpui_kit::test]
fn a_branch_that_follows_nothing_is_marked_with_its_remote_one(cx: &mut TestAppContext) {
    let f = open(cx, Some((Service::GitHub, TOKEN)), |_, _| {});
    let list = github_list(&f.login, "SUCCESS").replace("feature/export", "feature/login");
    f.server.post("/api/graphql", "pullRequests", &list);
    f.view.update(cx, |view, cx| view.reload_pulls(cx));
    cx.run_until_parked();
    let row = f.row(cx, &f.login);
    assert_eq!(
        f.label(cx, ("label-pull", row)),
        "#42 Export as CSV\nChecks passed"
    );
}

#[gpui_kit::test]
fn checks_that_run_are_looked_at_again(cx: &mut TestAppContext) {
    let f = open(cx, Some((Service::GitHub, TOKEN)), |server, _| {
        let newer = github_list("4242424242424242424242424242424242424242", "PENDING");
        server.post("/api/graphql", "pullRequests", &newer);
    });
    // The server has a commit that is not here.
    assert!(f.mark(cx).contains("fetch to see them"));
    let passed = github_list(&f.export, "SUCCESS");
    f.server.post("/api/graphql", "pullRequests", &passed);
    f.act(cx, |window, _| window.activate_window());
    f.wait(cx, 61);
    assert_eq!(f.server.asked().len(), 2);
    assert_eq!(f.mark(cx), "#42 Export as CSV\nChecks passed");
    // Once nothing runs, nothing is asked any more.
    f.wait(cx, 600);
    assert_eq!(f.server.asked().len(), 2);
}

#[gpui_kit::test]
fn a_failure_keeps_what_was_read(cx: &mut TestAppContext) {
    let f = open(cx, Some((Service::GitHub, TOKEN)), |server, export| {
        let list = github_list(export, "PENDING");
        server.post("/api/graphql", "pullRequests", &list);
    });
    f.server.say("POST", "/api/graphql", "", 502, "", "");
    f.act(cx, |window, _| window.activate_window());
    f.wait(cx, 61);
    assert!(f.shows(cx, "pulls-failed") && f.shows(cx, pull(42)));
    let list = github_list(&f.export, "SUCCESS");
    f.server.post("/api/graphql", "pullRequests", &list);
    f.click(cx, "pulls-failed");
    assert!(!f.shows(cx, "pulls-failed") && f.shows(cx, pull(42)));
}

#[gpui_kit::test]
fn a_session_that_ends_is_renewed_once(cx: &mut TestAppContext) {
    let old = r#"{"browser":{"token":"old","refresh":"r-1","until":5}}"#;
    let server_of = |server: &ApiServer| Program {
        service: Service::GitLab,
        server: server.address(),
        id: "fluxio-id".into(),
    };
    let mut program = None;
    let prepare = |server: &ApiServer, _: &str| {
        program = Some(server_of(server));
        let list = r#"{"data":{"project":{"mergeRequests":{"count":0,"nodes":[]}}}}"#;
        server.post("/api/graphql", "", list);
        let new = r#"{"access_token":"new","refresh_token":"r-2","expires_in":7200}"#;
        server.post("/oauth/token", "refresh_token=r-1", new);
    };
    let f = open(cx, Some((Service::GitLab, old)), prepare);
    cx.update(|cx| cx.set_global(Programs(vec![program.unwrap()])));
    // Before Fluxio was known there, the session could not go on.
    assert!(f.shows(cx, "pulls-failed"));
    f.click(cx, "pulls-failed");
    f.act(cx, |window, cx| window.press("escape", cx));
    f.view.update(cx, |view, cx| view.reload_pulls(cx));
    cx.run_until_parked();
    assert_eq!(f.label(cx, "section:Pulls"), "Merge requests 0");
    assert!(f.shows(cx, "pulls-none"));
    assert_eq!(f.server.asked().last().unwrap().login, "Bearer new");
    assert!(f.drawer.secrets()[0].contains("r-2"));
    assert_eq!(Settings::load(&f.settings).accounts.len(), 1);
}
