//! Signing in through the browser: Fluxio shows a code, and the service takes it on its own page.
//!
//! This is the device flow of RFC 8628. It needs no secret, and no server on this computer.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fluxio_core::{ForgeError, Service};
use reqwest::blocking::Client;
use reqwest::header::ACCEPT;
use serde::{Deserialize, Serialize};

use crate::http::{client, read, refusal, unreachable};

const DEVICE_CODE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// How often to ask, when the service does not say.
const USUAL_PACE: u64 = 5;

/// Where a service takes a code, for the program it knows as `app`.
#[derive(Clone, Debug)]
pub struct Browser {
    client: Client,
    server: String,
    app: String,
    paths: Paths,
}

#[derive(Clone, Copy, Debug)]
struct Paths {
    code: &'static str,
    token: &'static str,
    scope: &'static str,
}

/// What the user does in the browser.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    /// What to type there.
    pub code: String,
    pub page: String,
    /// How long to wait between two questions.
    pub pace: Duration,
    /// How long the code can be used.
    pub lasts: Duration,
    /// What proves that the answer is for this Fluxio.
    device: String,
}

/// What the service says while the user is in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    NotYet,
    /// Fluxio asks too often.
    SlowDown,
    Signed(Session),
}

/// What the service gives for an account, kept as a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    /// Gives another token once this one is too old, and can be used only once.
    pub refresh: Option<String>,
    /// When the token ends, in seconds since 1970; `None` if it does not.
    pub until: Option<u64>,
}

impl Session {
    /// Whether the token ends within `margin`.
    pub fn ends_within(&self, margin: Duration) -> bool {
        self.until
            .is_some_and(|until| until <= now() + margin.as_secs())
    }
}

/// Secrets never reach a message or a journal.
impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(•••)")
    }
}

impl fmt::Debug for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invitation(•••)")
    }
}

#[derive(Deserialize)]
struct Given {
    device_code: String,
    user_code: String,
    verification_uri: String,
    /// The same page, with the code already there.
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

/// A refusal has the same place as an answer: GitHub even calls it a success.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said<T> {
    Refused { error: String },
    Given(T),
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

impl From<Token> for Session {
    fn from(token: Token) -> Self {
        Self {
            token: token.access_token,
            refresh: token.refresh_token,
            until: token.expires_in.map(|lasts| now().saturating_add(lasts)),
        }
    }
}

impl Browser {
    /// `None` for the services that only take a token.
    pub fn new(service: Service, server: &str, app: &str) -> Option<Result<Self, ForgeError>> {
        let paths = match service {
            Service::GitHub => Paths {
                code: "/login/device/code",
                token: "/login/oauth/access_token",
                scope: "repo",
            },
            Service::GitLab => Paths {
                code: "/oauth/authorize_device",
                token: "/oauth/token",
                scope: "api",
            },
            Service::Bitbucket | Service::Gitea | Service::AzureDevOps => return None,
        };
        Some(client(server).map(|client| Self {
            client,
            server: server.to_owned(),
            app: app.to_owned(),
            paths,
        }))
    }

    /// Asks for a code to show to the user.
    pub fn invite(&self) -> Result<Invitation, ForgeError> {
        let given: Said<Given> = self.ask(self.paths.code, &[("scope", self.paths.scope)])?;
        let given = match given {
            Said::Given(given) => given,
            Said::Refused { error } => return Err(refused(&error)),
        };
        let page = given
            .verification_uri_complete
            .unwrap_or(given.verification_uri);
        // The page is opened in the browser: it has to be one of this server.
        if !page.starts_with(&format!("{}/", self.server)) {
            return Err(ForgeError::Unexpected("a page of another server".into()));
        }
        Ok(Invitation {
            code: given.user_code,
            page,
            pace: Duration::from_secs(given.interval.unwrap_or(USUAL_PACE).max(1)),
            lasts: Duration::from_secs(given.expires_in),
            device: given.device_code,
        })
    }

    /// Asks once whether the user has said yes.
    pub fn look(&self, invitation: &Invitation) -> Result<Reply, ForgeError> {
        let fields = [
            ("grant_type", DEVICE_CODE),
            ("device_code", &*invitation.device),
        ];
        match self.ask(self.paths.token, &fields)? {
            Said::Given(token) => Ok(Reply::Signed(Token::into(token))),
            Said::Refused { error } => match &*error {
                "authorization_pending" => Ok(Reply::NotYet),
                "slow_down" => Ok(Reply::SlowDown),
                _ => Err(refused(&error)),
            },
        }
    }

    /// Gives a token that lasts longer; `refresh` is of no use afterwards.
    pub fn renew(&self, refresh: &str) -> Result<Session, ForgeError> {
        let fields = [("grant_type", "refresh_token"), ("refresh_token", refresh)];
        match self.ask(self.paths.token, &fields)? {
            Said::Given(token) => Ok(Token::into(token)),
            Said::Refused { error } => Err(refused(&error)),
        }
    }

    fn ask<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<Said<T>, ForgeError> {
        let request = self.client.post(format!("{}{path}", self.server));
        let answer = request
            .header(ACCEPT, "application/json")
            .form(&[&[("client_id", &*self.app)], fields].concat())
            .send()
            .map_err(unreachable)?;
        // These two come with the reason, in the same words as the others.
        let says_why = matches!(answer.status().as_u16(), 400 | 401);
        match refusal(&answer).filter(|_| !says_why) {
            Some(refusal) => Err(refusal),
            None => read(answer),
        }
    }
}

/// `error` is a word of the standard, never something private.
fn refused(error: &str) -> ForgeError {
    match error {
        "access_denied" => ForgeError::Forbidden,
        "expired_token" | "invalid_grant" | "bad_refresh_token" => ForgeError::SignIn,
        _ => ForgeError::Unexpected(error.chars().take(60).collect()),
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}
