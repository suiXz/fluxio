//! GitHub, on github.com or on the server of a company.

use fluxio_core::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::graphql::{self, Nodes};
use crate::{Http, Login};

const LIST: &str = "query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) {
      totalCount nodes {
        number title isDraft url author { login } headRefName headRefOid baseRefName
        headRepository { nameWithOwner }
        commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } } } } }";

const CHECKS: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
      ... on CheckRun { name status conclusion detailsUrl }
      ... on StatusContext { context state targetUrl } } } } } } } } } }";

pub struct GitHub {
    http: Http,
    /// Where GraphQL is, under the address of the API.
    graphql: &'static str,
    repo: HostedRepo,
}

impl GitHub {
    pub fn new(repo: &HostedRepo, login: Login) -> Result<Self, ForgeError> {
        let (base, graphql) = match repo.server.as_str() {
            "https://github.com" => ("https://api.github.com", "/graphql"),
            server => (server, "/api/graphql"),
        };
        Ok(Self {
            http: Http::new(base, login)?,
            graphql,
            repo: repo.clone(),
        })
    }

    /// The owner and the name, which GitHub wants apart.
    fn place(&self) -> Value {
        let (owner, name) = self.repo.path.split_once('/').unwrap_or_default();
        json!({ "owner": owner, "name": name })
    }
}

#[derive(Deserialize)]
struct Viewer {
    viewer: User,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Root<T> {
    repository: Option<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    pull_requests: Pulls,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pulls {
    total_count: usize,
    #[serde(flatten)]
    list: Nodes<Pull>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u64,
    title: String,
    is_draft: bool,
    url: String,
    /// `None` once the account is deleted.
    author: Option<User>,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    head_repository: Option<Place>,
    commits: Nodes<Commit<Rollup>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Place {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Commit<T> {
    commit: WithChecks<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithChecks<T> {
    status_check_rollup: Option<T>,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnePull {
    pull_request: Option<PullChecks>,
}

#[derive(Deserialize)]
struct PullChecks {
    commits: Nodes<Commit<Contexts>>,
}

#[derive(Deserialize)]
struct Contexts {
    contexts: Nodes<Context>,
}

/// A check run of an app, or the older status of a commit.
#[derive(Deserialize)]
#[serde(untagged)]
enum Context {
    #[serde(rename_all = "camelCase")]
    Run {
        name: String,
        status: String,
        conclusion: Option<String>,
        details_url: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Status {
        context: String,
        state: String,
        target_url: Option<String>,
    },
}

/// Of a state or of a conclusion: GitHub uses the same words.
fn state(word: &str) -> CheckState {
    match word {
        "SUCCESS" => CheckState::Passed,
        "NEUTRAL" | "SKIPPED" | "STALE" => CheckState::Nothing,
        "PENDING" | "EXPECTED" => CheckState::Running,
        _ => CheckState::Failed,
    }
}

impl From<Context> for Check {
    fn from(context: Context) -> Self {
        match context {
            Context::Run {
                name,
                status,
                conclusion,
                details_url,
            } => Check {
                name,
                state: match conclusion {
                    Some(conclusion) if status == "COMPLETED" => state(&conclusion),
                    _ => CheckState::Running,
                },
                page: details_url,
            },
            Context::Status {
                context,
                state: word,
                target_url,
            } => Check {
                name: context,
                state: state(&word),
                page: target_url,
            },
        }
    }
}

impl Forge for GitHub {
    fn account(&self) -> Result<String, ForgeError> {
        let query = "{ viewer { login } }";
        let read = graphql::ask::<Viewer>(&self.http, self.graphql, query, json!({}))?;
        Ok(read.data.viewer.login)
    }

    fn pull_requests(&self) -> Result<PullRequests, ForgeError> {
        let read = graphql::ask::<Root<Repository>>(&self.http, self.graphql, LIST, self.place())?;
        let pulls = read.data.repository.ok_or(ForgeError::Missing)?;
        let pulls = pulls.pull_requests;
        let has_more = pulls.total_count > pulls.list.nodes.len();
        let shown = pulls.list.into_items().map(|pull| {
            let last = pull.commits.into_items().next();
            PullRequest {
                number: pull.number,
                title: pull.title,
                author: pull.author.map(|author| author.login).unwrap_or_default(),
                is_draft: pull.is_draft,
                source: PullSource {
                    repo: pull.head_repository.map(|place| place.name_with_owner),
                    branch: pull.head_ref_name,
                    commit: pull.head_ref_oid,
                },
                target: pull.base_ref_name,
                checks: Some(
                    match last.and_then(|last| last.commit.status_check_rollup) {
                        Some(rollup) => state(&rollup.state),
                        // Some tokens may read the pull requests, and not their checks.
                        None if read.is_partial => CheckState::Hidden,
                        None => CheckState::Nothing,
                    },
                ),
                page: pull.url,
            }
        });
        let shown = shown.collect();
        Ok(PullRequests { shown, has_more })
    }

    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError> {
        let mut variables = self.place();
        variables["number"] = pull.number.into();
        let read = graphql::ask::<Root<OnePull>>(&self.http, self.graphql, CHECKS, variables)?;
        let repository = read.data.repository.ok_or(ForgeError::Missing)?;
        let pull = repository.pull_request.ok_or(ForgeError::Missing)?;
        let last = pull.commits.into_items().next();
        match last.and_then(|last| last.commit.status_check_rollup) {
            Some(rollup) => Ok(rollup.contexts.into_items().map(Check::from).collect()),
            None if read.is_partial => Err(ForgeError::Forbidden),
            None => Ok(Vec::new()),
        }
    }
}
