mod common;

use common::{checks_of_first, named, open, three};
use fluxio_core::CheckState::{Failed, Passed, Running};
use fluxio_core::{Forge, ForgeError, PullRequests, Service};
use fluxio_testkit::ApiServer;

const PULLS: &str = "/org/proj/_apis/git/repositories/parser/pullrequests";
const ONE: &str = r#"{"pullRequestId":42,"title":"Export as CSV","isDraft":false,"createdBy":{"displayName":"bruno"},"sourceRefName":"refs/heads/feature/export","targetRefName":"refs/heads/main","lastMergeSourceCommit":{"commitId":"4242424242424242424242424242424242424242"},"repository":{"name":"parser","project":{"id":"p-1","name":"proj"}}}"#;
const OTHERS: &str = r#"
{"pullRequestId":41,"title":"Sort \"reports\"","isDraft":true,"createdBy":{"displayName":"chloe"},"sourceRefName":"refs/heads/main","targetRefName":"refs/heads/main","lastMergeSourceCommit":{"commitId":"4141414141414141414141414141414141414141"},"repository":{"name":"parser","project":{"id":"p-1","name":"proj"}},"forkSource":{"repository":{"name":"parser-chloe","project":{"id":"p-1","name":"proj"}}}},
{"pullRequestId":40,"title":"Éviter l’arrêt","createdBy":{"displayName":"alice"},"sourceRefName":"refs/heads/gone","targetRefName":"refs/heads/main","lastMergeSourceCommit":{"commitId":"4040404040404040404040404040404040404040"},"repository":{"name":"parser","project":{"id":"p-1","name":"proj"}},"forkSource":{"repository":null}}"#;

fn forge(server: &ApiServer) -> Box<dyn Forge> {
    open(server, Service::AzureDevOps, "org/proj/parser")
}

fn give(server: &ApiServer) {
    let list = format!(r#"{{"count":3,"value":[{ONE},{OTHERS}]}}"#);
    server.get(PULLS, &list);
}

#[test]
fn the_pull_requests_are_read_without_their_checks() {
    let server = ApiServer::start();
    give(&server);
    let address = server.address();
    let page = |number| format!("{address}/org/proj/_git/parser/pullrequest/{number}");
    let expected = PullRequests {
        shown: three("org/proj/parser", "org/proj/parser-chloe", [None; 3], page),
        has_more: false,
    };
    assert_eq!(forge(&server).pull_requests(), Ok(expected));
    // `:secret`: a password with no name.
    assert_eq!(server.asked()[0].login, "Basic OnNlY3JldA==");
}

#[test]
fn a_hundred_are_shown_at_most() {
    let server = ApiServer::start();
    let list = vec![ONE; 101].join(",");
    server.get(PULLS, &format!(r#"{{"value":[{list}]}}"#));
    let read = forge(&server).pull_requests().expect("the list");
    assert_eq!((read.shown.len(), read.has_more), (100, true));
}

#[test]
fn the_checks_are_the_builds_and_the_last_statuses() {
    let server = ApiServer::start();
    give(&server);
    server.get(
        "/org/proj/_apis/policy/evaluations?artifactId=vstfs:///CodeReview/CodeReviewId/p-1/42&",
        r#"{"value":[
        {"status":"approved","configuration":{"type":{"id":"0609b952-1397-4640-95ec-e00a01b2c241","displayName":"Build"},"settings":{"displayName":"Tests"}}},
        {"status":"queued","configuration":{"type":{"id":"0609b952-1397-4640-95ec-e00a01b2c241","displayName":"Build"},"settings":{"displayName":null}}},
        {"status":"rejected","configuration":{"type":{"id":"fa4e907d-c16b-4a4c-9dfa-4906e5d171dd","displayName":"Minimum number of reviewers"},"settings":{}}}]}"#,
    );
    server.get(
        &format!("{PULLS}/42/statuses"),
        r#"{"value":[{"id":1,"state":"pending","context":{"name":"Lint"},"targetUrl":null},
        {"id":2,"state":"failed","context":{"name":"Lint"},"targetUrl":"https://example.test/2"}]}"#,
    );
    let pulls = forge(&server).pull_requests().expect("the list").shown;
    let expected = named(&[("Tests", Passed), ("Build", Running), ("Lint", Failed)]);
    let first = forge(&server);
    assert_eq!(first.pull_requests().expect("the list").shown, pulls);
    assert_eq!(checks_of_first(&*first, &pulls), expected);

    // One that never read the list finds the project by itself.
    server.get(&format!("{PULLS}/42?"), ONE);
    assert_eq!(checks_of_first(&*forge(&server), &pulls), expected);
}

#[test]
fn a_wrong_token_is_not_taken_for_an_account() {
    let server = ApiServer::start();
    let answer = |name| format!(r#"{{"authenticatedUser":{{"providerDisplayName":"{name}"}}}}"#);
    server.get("/org/_apis/connectionData", &answer("Anonymous"));
    assert_eq!(forge(&server).account(), Err(ForgeError::SignIn));
    server.get("/org/_apis/connectionData", &answer("Alice"));
    assert_eq!(forge(&server).account(), Ok("Alice".into()));
}

#[test]
fn a_path_that_is_not_one_of_azure_devops_is_refused() {
    let repo = fluxio_core::HostedRepo {
        server: "https://dev.azure.com".into(),
        path: "org/parser".into(),
    };
    let login = fluxio_forge::Login::Token(common::TOKEN.into());
    let opened = fluxio_forge::open(Service::AzureDevOps, &repo, login);
    assert!(matches!(opened.err(), Some(ForgeError::Missing)));
}
