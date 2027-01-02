use std::time::Duration;

use fluxio_core::{ForgeError, HostedRepo, Service};
use fluxio_forge::{Browser, Invitation, Reply, rights, token_page};
use fluxio_testkit::ApiServer;

fn browser(server: &ApiServer, service: Service) -> Browser {
    let browser = Browser::new(service, &server.address(), "fluxio-id");
    browser.expect("a browser will do").expect("a client")
}

fn invite(server: &ApiServer, browser: &Browser, path: &str) -> Invitation {
    let page = format!("{}/device", server.address());
    let answer = format!(
        r#"{{"device_code":"d/1","user_code":"WDJB-MJHT","verification_uri":"{page}","expires_in":900,"interval":7}}"#
    );
    server.post(path, "client_id=fluxio-id&scope=", &answer);
    browser.invite().expect("a code")
}

#[test]
fn github_takes_a_code() {
    let server = ApiServer::start();
    let browser = browser(&server, Service::GitHub);
    let invitation = invite(&server, &browser, "/login/device/code");
    assert_eq!(invitation.code, "WDJB-MJHT");
    assert_eq!(invitation.page, format!("{}/device", server.address()));
    assert_eq!(invitation.pace, Duration::from_secs(7));
    assert_eq!(invitation.lasts, Duration::from_secs(900));
    assert!(String::from_utf8_lossy(&server.asked()[0].body).ends_with("scope=repo"));

    // GitHub says "not yet" with a 200.
    let path = "/login/oauth/access_token";
    let mine = "device_code=d%2F1";
    for (error, reply) in [
        ("authorization_pending", Ok(Reply::NotYet)),
        ("slow_down", Ok(Reply::SlowDown)),
        ("access_denied", Err(ForgeError::Forbidden)),
        ("expired_token", Err(ForgeError::SignIn)),
    ] {
        server.post(path, mine, &format!(r#"{{"error":"{error}"}}"#));
        assert_eq!(browser.look(&invitation), reply, "{error}");
    }
    server.post(path, mine, r#"{"access_token":"gho_1","scope":"repo"}"#);
    let Ok(Reply::Signed(session)) = browser.look(&invitation) else {
        panic!("signed in");
    };
    assert_eq!((&*session.token, session.refresh.clone()), ("gho_1", None));
    assert!(!session.ends_within(Duration::MAX / 2));
    assert!(!format!("{session:?} {invitation:?}").contains("gho_1"));
}

#[test]
fn a_session_of_gitlab_is_renewed() {
    let server = ApiServer::start();
    let browser = browser(&server, Service::GitLab);
    let invitation = invite(&server, &browser, "/oauth/authorize_device");
    let pending = r#"{"error":"authorization_pending"}"#;
    server.say("POST", "/oauth/token", "device_code", 400, "", pending);
    assert_eq!(browser.look(&invitation), Ok(Reply::NotYet));

    let token = |token| {
        format!(r#"{{"access_token":"{token}","refresh_token":"r-{token}","expires_in":7200}}"#)
    };
    server.post("/oauth/token", "device_code", &token("one"));
    let Ok(Reply::Signed(one)) = browser.look(&invitation) else {
        panic!("signed in");
    };
    assert!(!one.ends_within(Duration::from_secs(60)));
    assert!(one.ends_within(Duration::from_secs(7300)));

    let refresh = one.refresh.expect("a way to go on");
    server.post("/oauth/token", "refresh_token=r-one", &token("two"));
    assert_eq!(browser.renew(&refresh).expect("another token").token, "two");
    let gone = r#"{"error":"invalid_grant"}"#;
    server.say("POST", "/oauth/token", "refresh_token=r-one", 400, "", gone);
    assert_eq!(browser.renew(&refresh), Err(ForgeError::SignIn));
}

#[test]
fn a_page_of_another_server_is_not_opened() {
    let server = ApiServer::start();
    let answer = r#"{"device_code":"d","user_code":"c","verification_uri":"https://evil.test/","expires_in":9}"#;
    server.post("/login/device/code", "", answer);
    let invited = browser(&server, Service::GitHub).invite();
    assert!(matches!(invited, Err(ForgeError::Unexpected(_))));
}

#[test]
fn the_other_services_want_a_token() {
    for service in [Service::Bitbucket, Service::Gitea, Service::AzureDevOps] {
        assert!(Browser::new(service, "https://a.test", "x").is_none());
        assert!(!rights(service).is_empty());
    }
    let repo = HostedRepo {
        server: "https://dev.azure.com".into(),
        path: "org/proj/parser".into(),
    };
    let page = token_page(Service::AzureDevOps, &repo);
    assert_eq!(page, "https://dev.azure.com/org/_usersSettings/tokens");
}
