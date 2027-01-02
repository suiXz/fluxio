mod common;

use common::{checks_of_first, named, open, three};
use fluxio_core::CheckState::{Failed, Nothing, Passed, Running};
use fluxio_core::{Forge, PullRequests, Service};
use fluxio_testkit::ApiServer;

const REPO: &str = "/api/v1/repos/team/parser";
const LIST: &str = r#"[
{"number":42,"title":"Export as CSV","draft":false,"html_url":"https://codeberg.org/team/parser/pulls/42","user":{"login":"bruno"},"head":{"ref":"feature/export","sha":"4242424242424242424242424242424242424242","repo":{"full_name":"team/parser"}},"base":{"ref":"main","sha":"1111111111111111111111111111111111111111","repo":{"full_name":"team/parser"}}},
{"number":41,"title":"Sort \"reports\"","draft":true,"html_url":"https://codeberg.org/team/parser/pulls/41","user":{"login":"chloe"},"head":{"ref":"main","sha":"4141414141414141414141414141414141414141","repo":{"full_name":"chloe/parser"}},"base":{"ref":"main","sha":"1111111111111111111111111111111111111111","repo":null}},
{"number":40,"title":"Éviter l’arrêt","html_url":"https://codeberg.org/team/parser/pulls/40","user":{"login":"alice"},"head":{"ref":"gone","sha":"4040404040404040404040404040404040404040","repo":null},"base":{"ref":"main","sha":"1111111111111111111111111111111111111111","repo":null}}]"#;

fn forge(server: &ApiServer) -> Box<dyn Forge> {
    open(server, Service::Gitea, "team/parser")
}

fn give(server: &ApiServer, total: &str, list: &str) {
    let target = format!("{REPO}/pulls");
    server.say("GET", &target, "", 200, total, list);
}

#[test]
fn the_pull_requests_are_read_without_their_checks() {
    let server = ApiServer::start();
    give(&server, "X-Total-Count: 3", LIST);
    let page = |number| format!("https://codeberg.org/team/parser/pulls/{number}");
    let expected = PullRequests {
        shown: three("team/parser", "chloe/parser", [None; 3], page),
        has_more: false,
    };
    assert_eq!(forge(&server).pull_requests(), Ok(expected));
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn a_server_that_does_not_count_is_read_until_an_empty_page() {
    let server = ApiServer::start();
    give(&server, "", LIST);
    let target = format!("{REPO}/pulls?state=open&sort=recentupdate&limit=50&page=2");
    server.get(&target, "[]");
    let read = forge(&server).pull_requests().expect("the list");
    assert_eq!((read.shown.len(), read.has_more), (3, false));
}

#[test]
fn an_old_server_says_a_draft_in_the_title() {
    let server = ApiServer::start();
    for (title, is_draft) in [
        ("WIP: Export", true),
        ("[wip] Export", true),
        ("Wipe the cache", false),
        ("é", false),
    ] {
        give(
            &server,
            "X-Total-Count: 3",
            &LIST.replace("Export as CSV", title),
        );
        let read = forge(&server).pull_requests().expect("the list");
        assert_eq!(read.shown[0].is_draft, is_draft, "{title}");
    }
}

#[test]
fn the_checks_are_those_of_the_last_commit() {
    let server = ApiServer::start();
    give(&server, "X-Total-Count: 3", LIST);
    let status = format!("{REPO}/commits/4242424242424242424242424242424242424242/status");
    server.get(
        &status,
        r#"{"state":"failure","statuses":[
        {"context":"Tests","status":"success","target_url":"https://ci.example.test/1"},
        {"context":"Lint","status":"failure","target_url":"/team/parser/actions/runs/2"},
        {"context":"Build","status":"pending","target_url":""},
        {"context":"Spelling","status":"skipped","target_url":null}]}"#,
    );
    let forge = forge(&server);
    let pulls = forge.pull_requests().expect("the list").shown;
    let expected = [
        ("Tests", Passed),
        ("Lint", Failed),
        ("Build", Running),
        ("Spelling", Nothing),
    ];
    assert_eq!(checks_of_first(&*forge, &pulls), named(&expected));
    server.get(&status, r#"{"state":"","statuses":null}"#);
    assert_eq!(forge.checks(&pulls[0]), Ok(Vec::new()));
}

#[test]
fn the_account_has_a_name() {
    let server = ApiServer::start();
    server.get("/api/v1/user", r#"{"login":"alice"}"#);
    assert_eq!(forge(&server).account(), Ok("alice".into()));
}
