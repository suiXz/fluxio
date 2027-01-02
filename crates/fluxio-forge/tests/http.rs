//! What is the same for every service.

use std::time::Duration;

use fluxio_core::ForgeError;
use fluxio_forge::{Http, Login, MAX_ANSWER};
use fluxio_testkit::ApiServer;
use serde_json::{Value, json};

fn token() -> Login {
    Login::Token("secret".into())
}

fn ask(server: &ApiServer) -> Result<Value, ForgeError> {
    let http = Http::new(server.address(), token()).expect("a client");
    http.get("/a")
}

#[test]
fn each_request_says_who_asks() {
    let server = ApiServer::start();
    server.get("/a", "1");
    server.post("/b", r#""of":2"#, "2");
    assert_eq!(ask(&server), Ok(json!(1)));

    let login = Login::Named {
        name: "me".into(),
        token: "a".into(),
    };
    let http = Http::new(server.address(), login).expect("a client");
    assert_eq!(http.post("/b", &json!({"of": 2})), Ok(json!(2)));

    let logins: Vec<String> = server.asked().into_iter().map(|r| r.login).collect();
    assert_eq!(logins, ["Bearer secret", "Basic bWU6YQ=="]);
}

#[test]
fn a_refusal_says_what_to_do() {
    for (status, headers, expected) in [
        (401, "", ForgeError::SignIn),
        (203, "", ForgeError::SignIn),
        (403, "", ForgeError::Forbidden),
        (404, "", ForgeError::Missing),
        (403, "X-RateLimit-Remaining: 0", ForgeError::Busy(None)),
        (
            403,
            "Retry-After: 60",
            ForgeError::Busy(Some(Duration::from_secs(60))),
        ),
        (
            429,
            "Retry-After: 5",
            ForgeError::Busy(Some(Duration::from_secs(5))),
        ),
    ] {
        let server = ApiServer::start();
        server.refuse(status, headers);
        assert_eq!(ask(&server), Err(expected), "{status} {headers}");
    }
}

#[test]
fn a_server_in_trouble_is_not_reached() {
    let server = ApiServer::start();
    server.refuse(502, "");
    assert!(matches!(ask(&server), Err(ForgeError::Unreachable(_))));
    server.refuse(400, "");
    assert!(matches!(ask(&server), Err(ForgeError::Unexpected(_))));
}

#[test]
fn the_token_never_goes_to_another_server() {
    let (server, other) = (ApiServer::start(), ApiServer::start());
    other.get("/", "1");
    server.refuse(302, &format!("Location: {}/a", other.address()));
    assert_eq!(ask(&server), Err(ForgeError::SignIn));
    assert!(other.asked().is_empty());
}

#[test]
fn a_repository_that_moved_on_its_server_is_followed() {
    let server = ApiServer::start();
    server.get("/new", "1");
    server.say("GET", "/a", "", 301, "Location: /new", "");
    assert_eq!(ask(&server), Ok(json!(1)));
}

#[test]
fn a_server_that_sends_in_circles_is_left() {
    let server = ApiServer::start();
    server.refuse(302, "Location: /a");
    assert_eq!(ask(&server), Err(ForgeError::SignIn));
    assert!(server.asked().len() < 6);
}

#[test]
fn an_answer_too_long_or_unreadable_is_refused() {
    let server = ApiServer::start();
    server.get("/a", &format!("\"{}\"", "a".repeat(MAX_ANSWER as usize)));
    assert!(matches!(ask(&server), Err(ForgeError::Unexpected(_))));
    server.get("/a", "<html>");
    assert!(matches!(ask(&server), Err(ForgeError::Unexpected(_))));
}

#[test]
fn a_strange_answer_is_not_quoted() {
    let server = ApiServer::start();
    server.get("/a", r#""private""#);
    let http = Http::new(server.address(), token()).expect("a client");
    let Err(ForgeError::Unexpected(why)) = http.get::<u64>("/a") else {
        panic!("a number was wanted");
    };
    assert!(!why.contains("private"), "{why}");
}

#[test]
fn a_secret_is_not_written_anywhere() {
    let http = Http::new("https://example.test/private", token()).expect("a client");
    assert!(!format!("{http:?}").contains("secret"));
    // Nothing listens there.
    let http = Http::new("http://127.0.0.1:1/private", token()).expect("a client");
    let Err(ForgeError::Unreachable(why)) = http.get::<Value>("/a") else {
        panic!("nothing should answer");
    };
    assert!(!why.contains("private"), "{why}");
}
