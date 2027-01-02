mod common;

use common::{checks_of_first, named, open, three};
use fluxio_core::CheckState::{Failed, Nothing, Passed, Running};
use fluxio_core::{Forge, ForgeError, PullRequests, Service};
use fluxio_testkit::ApiServer;

const LIST: &str = r#"{"data":{"project":{"mergeRequests":{"count":140,"nodes":[
{"iid":"42","title":"Export as CSV","draft":false,"webUrl":"https://gitlab.com/team/parser/-/merge_requests/42","author":{"username":"bruno"},"sourceBranch":"feature/export","targetBranch":"main","diffHeadSha":"4242424242424242424242424242424242424242","sourceProject":{"fullPath":"team/parser"},"headPipeline":{"status":"SUCCESS"}},
{"iid":"41","title":"Sort \"reports\"","draft":true,"webUrl":"https://gitlab.com/team/parser/-/merge_requests/41","author":{"username":"chloe"},"sourceBranch":"main","targetBranch":"main","diffHeadSha":"4141414141414141414141414141414141414141","sourceProject":{"fullPath":"chloe/parser"},"headPipeline":{"status":"WAITING_FOR_RESOURCE"}},
{"iid":"40","title":"Éviter l’arrêt","draft":false,"webUrl":"https://gitlab.com/team/parser/-/merge_requests/40","author":{"username":"alice"},"sourceBranch":"gone","targetBranch":"main","diffHeadSha":"4040404040404040404040404040404040404040","sourceProject":null,"headPipeline":null}]}}}}"#;

fn forge(server: &ApiServer) -> Box<dyn Forge> {
    open(server, Service::GitLab, "team/parser")
}

#[test]
fn the_merge_requests_come_with_their_checks() {
    let server = ApiServer::start();
    server.post("/api/graphql", r#""path":"team/parser""#, LIST);
    let page = |number| format!("https://gitlab.com/team/parser/-/merge_requests/{number}");
    let checks = [Some(Passed), Some(Running), Some(Nothing)];
    let expected = PullRequests {
        shown: three("team/parser", "chloe/parser", checks, page),
        has_more: true,
    };
    assert_eq!(forge(&server).pull_requests(), Ok(expected));
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn a_job_that_may_fail_does_not_count() {
    let server = ApiServer::start();
    server.post("/api/graphql", "mergeRequests", LIST);
    server.post(
        "/api/graphql",
        r#""number":"42""#,
        r#"{"data":{"project":{"mergeRequest":{"headPipeline":{"jobs":{"nodes":[
        {"name":"Tests","status":"SUCCESS","allowFailure":false,"webPath":"/team/parser/-/jobs/1"},
        {"name":"Lint","status":"FAILED","allowFailure":false,"webPath":"/team/parser/-/jobs/2"},
        {"name":"Spelling","status":"FAILED","allowFailure":true,"webPath":null},
        {"name":"Deploy","status":"MANUAL","allowFailure":true,"webPath":null},null]}}}}}}"#,
    );
    let forge = forge(&server);
    let pulls = forge.pull_requests().expect("the list").shown;
    let expected = [
        ("Tests", Passed),
        ("Lint", Failed),
        ("Spelling", Nothing),
        ("Deploy", Nothing),
    ];
    assert_eq!(checks_of_first(&*forge, &pulls), named(&expected));
    let page = forge.checks(&pulls[0]).expect("the checks")[0].page.clone();
    let expected = format!("{}/team/parser/-/jobs/1", server.address());
    assert_eq!(page, Some(expected));
}

#[test]
fn a_project_out_of_sight_or_without_merge_requests_is_told_apart() {
    let server = ApiServer::start();
    server.post("/api/graphql", "", r#"{"data":{"project":null}}"#);
    assert_eq!(forge(&server).pull_requests(), Err(ForgeError::Missing));
    let off = r#"{"data":{"project":{"mergeRequests":null}}}"#;
    server.post("/api/graphql", "", off);
    assert_eq!(forge(&server).pull_requests(), Ok(PullRequests::default()));
}

#[test]
fn the_account_has_a_name() {
    let server = ApiServer::start();
    let known = r#"{"data":{"currentUser":{"username":"alice"}}}"#;
    server.post("/api/graphql", "currentUser", known);
    assert_eq!(forge(&server).account(), Ok("alice".into()));
    let unknown = r#"{"data":{"currentUser":null}}"#;
    server.post("/api/graphql", "currentUser", unknown);
    assert_eq!(forge(&server).account(), Err(ForgeError::SignIn));
}
