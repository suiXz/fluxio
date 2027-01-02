//! GraphQL, which GitHub and GitLab speak: one question for a whole list.

use fluxio_core::ForgeError;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Http;
use crate::http::unreadable;

#[derive(Deserialize)]
struct Answer<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    /// Only GitHub gives one.
    #[serde(rename = "type", default)]
    kind: String,
}

/// What was read, and whether some of it was held back.
pub(crate) struct Read<T> {
    pub data: T,
    pub is_partial: bool,
}

pub(crate) fn ask<T: DeserializeOwned>(
    http: &Http,
    path: &str,
    query: &str,
    variables: Value,
) -> Result<Read<T>, ForgeError> {
    // The first read is loose: an error may leave `data` without what `T` needs.
    let body = json!({ "query": query, "variables": variables });
    let answer: Answer<Value> = http.post(path, &body)?;
    let refusal = answer
        .errors
        .first()
        .map(|problem| match problem.kind.as_str() {
            "RATE_LIMITED" | "RATE_LIMIT" => ForgeError::Busy(None),
            "FORBIDDEN" | "INSUFFICIENT_SCOPES" => ForgeError::Forbidden,
            "NOT_FOUND" => ForgeError::Missing,
            // The words of the service may name something private.
            _ => ForgeError::Unexpected("the question was refused".into()),
        });
    let is_partial = refusal.is_some();
    let read = answer.data.map(serde_json::from_value::<T>);
    match (read, refusal) {
        (Some(Ok(data)), _) => Ok(Read { data, is_partial }),
        (_, Some(refusal)) => Err(refusal),
        (Some(Err(error)), None) => Err(unreadable(&error)),
        (None, None) => Err(ForgeError::Unexpected("no data".into())),
    }
}

/// A list of GraphQL, whose items may be held back one by one.
#[derive(Deserialize)]
pub(crate) struct Nodes<T> {
    pub nodes: Vec<Option<T>>,
}

impl<T> Nodes<T> {
    pub fn into_items(self) -> impl Iterator<Item = T> {
        self.nodes.into_iter().flatten()
    }
}
