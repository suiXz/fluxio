mod common;

use common::{checks_of_first, named, open, three};
use fluxio_core::CheckState::{Failed, Passed, Running};
use fluxio_core::{Forge, HostedRepo, PullRequests, Service};
use fluxio_forge::Login;
use fluxio_testkit::ApiServer;

const PULLS: &str = "/2.0/repositories/team/parser/pullrequests";
const LIST: &str = r#"{"size":3,"values":[
{"id":42,"title":"Export as CSV","draft":false,"author":{"display_name":"bruno"},"links":{"html":{"href":"https://bitbucket.org/team/parser/pull-requests/42"}},"source":{"branch":{"name":"feature/export"},"commit":{"hash":"4242424242424242424242424242424242424242"},"repository":{"full_name":"team/parser"}},"destination":{"branch":{"name":"main"}}},
{"id":41,"title":"Sort \"reports\"","draft":true,"author":{"display_name":"chloe"},"links":{"html":{"href":"https://bitbucket.org/team/parser/pull-requests/41"}},"source":{"branch":{"name":"main"},"commit":{"hash":"4141414141414141414141414141414141414141"},"repository":{"full_name":"chloe/parser"}},"destination":{"branch":{"name":"main"}}},
{"id":40,"title":"Éviter l’arrêt","author":{"display_name":"alice"},"links":{"html":{"href":"https://bitbucket.org/team/parser/pull-requests/40"}},"source":{"branch":{"name":"gone"},"commit":{"hash":"4040404040404040404040404040404040404040"},"repository":null},"destination":{"branch":{"name":"main"}}}]}"#;

fn forge(server: &ApiServer) -> Box<dyn Forge> {
    open(server, Service::Bitbucket, "team/parser")
}

#[test]
fn the_pull_requests_are_read_without_their_checks() {
    let server = ApiServer::start();
    server.get(PULLS, LIST);
    let page = |number| format!("https://bitbucket.org/team/parser/pull-requests/{number}");
    let expected = PullRequests {
        shown: three("team/parser", "chloe/parser", [None; 3], page),
        has_more: false,
    };
    assert_eq!(forge(&server).pull_requests(), Ok(expected));
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn two_pages_are_read_at_most() {
    let server = ApiServer::start();
    server.get(PULLS, &LIST.replace("\"size\":3", "\"size\":900"));
    let read = forge(&server).pull_requests().expect("the list");
    assert!(read.has_more);
    let pages: Vec<bool> = server
        .asked()
        .iter()
        .map(|asked| asked.target.contains("&page=2&"))
        .collect();
    assert_eq!(pages, [false, true]);
}

#[test]
fn the_checks_are_asked_one_pull_request_at_a_time() {
    let server = ApiServer::start();
    server.get(PULLS, LIST);
    server.get(
        &format!("{PULLS}/42/statuses"),
        r#"{"values":[{"key":"1","name":"Tests","state":"SUCCESSFUL","url":"https://example.test/1"},
        {"key":"lint","name":null,"state":"STOPPED"},{"key":"3","name":"Build","state":"INPROGRESS"}]}"#,
    );
    let forge = forge(&server);
    let pulls = forge.pull_requests().expect("the list").shown;
    let expected = [("Tests", Passed), ("lint", Failed), ("Build", Running)];
    assert_eq!(checks_of_first(&*forge, &pulls), named(&expected));
}

#[test]
fn the_address_of_the_account_goes_with_the_token() {
    let server = ApiServer::start();
    server.get(
        "/2.0/repositories/team/parser?",
        r#"{"full_name":"team/parser"}"#,
    );
    let repo = HostedRepo {
        server: server.address(),
        path: "team/parser".into(),
    };
    let login = Login::Named {
        name: "me".into(),
        token: "a".into(),
    };
    let forge = fluxio_forge::open(Service::Bitbucket, &repo, login).expect("a client");
    assert_eq!(forge.account(), Ok("me".into()));
    assert_eq!(server.asked()[0].login, "Basic bWU6YQ==");
}
