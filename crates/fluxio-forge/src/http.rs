//! The requests, the same for every service: who asks, what is refused, and how much is read.

use std::fmt;
use std::io::Read;
use std::time::Duration;

use fluxio_core::ForgeError;
use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::de::DeserializeOwned;

/// Far more than a hundred pull requests take.
pub const MAX_ANSWER: u64 = 2 * 1024 * 1024;
/// How long a request may take.
const PATIENCE: Duration = Duration::from_secs(30);
const MAX_MOVES: usize = 3;

/// How the account proves itself.
#[derive(Clone, PartialEq, Eq)]
pub enum Login {
    Token(String),
    /// Some services want a name with the token.
    Named {
        name: String,
        token: String,
    },
}

/// The token never reaches a message or a journal.
impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Login(•••)")
    }
}

/// Asks one server, under one account.
#[derive(Clone, Debug)]
pub struct Http {
    client: Client,
    /// What every path is added to.
    base: String,
    login: Login,
}

impl Http {
    /// `base` is the address of the API, with no slash at the end.
    pub fn new(base: impl Into<String>, login: Login) -> Result<Self, ForgeError> {
        let base = base.into();
        // The token goes to this server only, even if it sends somewhere else.
        let stay = Policy::custom(|attempt| {
            let place = |url: &reqwest::Url| {
                let host = url.host_str().map(str::to_owned);
                (url.scheme().to_owned(), host, url.port_or_known_default())
            };
            let same = attempt.previous().first().map(place) == Some(place(attempt.url()));
            if same && attempt.previous().len() <= MAX_MOVES {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let client = Client::builder()
            .user_agent("Fluxio")
            .timeout(PATIENCE)
            .redirect(stay)
            .https_only(base.starts_with("https://"))
            .build()
            .map_err(unreachable)?;
        Ok(Self {
            client,
            base,
            login,
        })
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ForgeError> {
        self.send(self.client.get(format!("{}{path}", self.base)))
    }

    /// Sends `body`, and reads the answer, both in JSON.
    pub fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, ForgeError> {
        let request = self.client.post(format!("{}{path}", self.base));
        let request = request.header(CONTENT_TYPE, "application/json");
        self.send(request.body(body.to_string()))
    }

    fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, ForgeError> {
        let request = match &self.login {
            Login::Token(token) => request.bearer_auth(token),
            Login::Named { name, token } => request.basic_auth(name, Some(token)),
        };
        let answer = request.send().map_err(unreachable)?;
        if let Some(refusal) = refusal(&answer) {
            return Err(refusal);
        }
        let mut text = Vec::new();
        let mut limited = answer.take(MAX_ANSWER + 1);
        let read = limited.read_to_end(&mut text);
        read.map_err(|error| ForgeError::Unreachable(error.to_string()))?;
        if text.len() as u64 > MAX_ANSWER {
            return Err(ForgeError::Unexpected("too long".into()));
        }
        // The error says where, not what: the answer may hold something private.
        serde_json::from_slice(&text).map_err(|error| ForgeError::Unexpected(error.to_string()))
    }
}

/// The address may hold a name or a path that nobody else should read.
fn unreachable(error: reqwest::Error) -> ForgeError {
    ForgeError::Unreachable(error.without_url().to_string())
}

fn refusal(answer: &Response) -> Option<ForgeError> {
    let (status, headers) = (answer.status(), answer.headers());
    let is_spent = header(headers, "x-ratelimit-remaining") == Some("0");
    match status {
        // Azure DevOps shows its sign-in page, and calls it a success.
        StatusCode::UNAUTHORIZED | StatusCode::NON_AUTHORITATIVE_INFORMATION => {
            Some(ForgeError::SignIn)
        }
        StatusCode::TOO_MANY_REQUESTS => Some(ForgeError::Busy(wait(headers))),
        StatusCode::FORBIDDEN if is_spent || headers.contains_key(RETRY_AFTER) => {
            Some(ForgeError::Busy(wait(headers)))
        }
        StatusCode::FORBIDDEN => Some(ForgeError::Forbidden),
        StatusCode::NOT_FOUND => Some(ForgeError::Missing),
        // Sent to another server: a page to sign in.
        _ if status.is_redirection() => Some(ForgeError::SignIn),
        _ if status.is_server_error() => Some(ForgeError::Unreachable(status.to_string())),
        _ if !status.is_success() => Some(ForgeError::Unexpected(status.to_string())),
        _ => None,
    }
}

/// In seconds; a service may give a date instead, which is left out.
fn wait(headers: &HeaderMap) -> Option<Duration> {
    let seconds = header(headers, RETRY_AFTER.as_str())?.parse().ok()?;
    Some(Duration::from_secs(seconds))
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}
