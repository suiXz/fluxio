mod common;

use common::{checks_of_first, named, open, three};
use fluxio_core::CheckState::{Failed, Hidden, Nothing, Passed, Running};
use fluxio_core::{Forge, ForgeError, PullRequests, Service};
use fluxio_testkit::ApiServer;

const LIST: &str = r#"{"data":{"repository":{"pullRequests":{"totalCount":3,"nodes":[
{"number":42,"title":"Export as CSV","isDraft":false,"url":"https://github.com/team/parser/pull/42","author":{"login":"bruno"},"headRefName":"feature/export","headRefOid":"4242424242424242424242424242424242424242","baseRefName":"main","headRepository":{"nameWithOwner":"team/parser"},"commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"SUCCESS"}}}]}},
{"number":41,"title":"Sort \"reports\"","isDraft":true,"url":"https://github.com/team/parser/pull/41","author":{"login":"chloe"},"headRefName":"main","headRefOid":"4141414141414141414141414141414141414141","baseRefName":"main","headRepository":{"nameWithOwner":"chloe/parser"},"commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"PENDING"}}}]}},
{"number":40,"title":"Éviter l’arrêt","isDraft":false,"url":"https://github.com/team/parser/pull/40","author":{"login":"alice"},"headRefName":"gone","headRefOid":"4040404040404040404040404040404040404040","baseRefName":"main","headRepository":null,"commits":{"nodes":[{"commit":{"statusCheckRollup":null}}]}}]}}}}"#;

fn forge(server: &ApiServer) -> Box<dyn Forge> {
    open(server, Service::GitHub, "team/parser")
}

#[test]
fn the_pull_requests_come_with_their_checks() {
    let server = ApiServer::start();
    server.post("/api/graphql", r#""owner":"team""#, LIST);
    let page = |number| format!("https://github.com/team/parser/pull/{number}");
    let checks = [Some(Passed), Some(Running), Some(Nothing)];
    let expected = PullRequests {
        shown: three("team/parser", "chloe/parser", checks, page),
        has_more: false,
    };
    assert_eq!(forge(&server).pull_requests(), Ok(expected));
    let asked = server.asked();
    assert_eq!(asked.len(), 1);
    assert!(String::from_utf8_lossy(&asked[0].body).contains(r#""name":"parser""#));
}

#[test]
fn both_kinds_of_checks_are_read() {
    let server = ApiServer::start();
    server.post("/api/graphql", "pullRequests", LIST);
    server.post(
        "/api/graphql",
        r#""number":42"#,
        r#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[
        {"name":"Tests","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://github.com/team/parser/runs/1"},
        {"name":"Lint","status":"COMPLETED","conclusion":"TIMED_OUT","detailsUrl":null},
        {"name":"Spelling","status":"COMPLETED","conclusion":"SKIPPED","detailsUrl":null},
        {"name":"Build","status":"IN_PROGRESS","conclusion":null,"detailsUrl":null},
        {"context":"ci/old","state":"ERROR","targetUrl":null}]}}}}]}}}}}"#,
    );
    let forge = forge(&server);
    let pulls = forge.pull_requests().expect("the list").shown;
    let expected = [
        ("Tests", Passed),
        ("Lint", Failed),
        ("Spelling", Nothing),
        ("Build", Running),
        ("ci/old", Failed),
    ];
    assert_eq!(checks_of_first(&*forge, &pulls), named(&expected));
}

#[test]
fn checks_that_a_token_may_not_read_are_said_hidden() {
    let server = ApiServer::start();
    let errors = r#""errors":[{"type":"FORBIDDEN","message":"no"}]}"#;
    let partial = format!("{},{errors}", LIST.strip_suffix('}').expect("a brace"));
    server.post("/api/graphql", "pullRequests", &partial);
    let forge = forge(&server);
    let pulls = forge.pull_requests().expect("the list").shown;
    assert_eq!(pulls[2].checks, Some(Hidden));

    let none = r#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"statusCheckRollup":null}}]}}}},"#;
    server.post("/api/graphql", "contexts", &format!("{none}{errors}"));
    assert_eq!(forge.checks(&pulls[0]), Err(ForgeError::Forbidden));
}

#[test]
fn a_refusal_says_what_to_do() {
    for (kind, expected) in [
        ("NOT_FOUND", ForgeError::Missing),
        ("RATE_LIMITED", ForgeError::Busy(None)),
        ("FORBIDDEN", ForgeError::Forbidden),
    ] {
        let server = ApiServer::start();
        let answer = format!(
            r#"{{"data":{{"viewer":null}},"errors":[{{"type":"{kind}","message":"no"}}]}}"#
        );
        server.post("/api/graphql", "", &answer);
        assert_eq!(forge(&server).account(), Err(expected), "{kind}");
    }
}

#[test]
fn the_account_has_a_name() {
    let server = ApiServer::start();
    let answer = r#"{"data":{"viewer":{"login":"alice"}}}"#;
    server.post("/api/graphql", "viewer", answer);
    assert_eq!(forge(&server).account(), Ok("alice".into()));
}
