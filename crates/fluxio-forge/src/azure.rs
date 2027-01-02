//! Azure DevOps, in the cloud of Microsoft.

use std::sync::OnceLock;

use fluxio_core::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
};
use serde::Deserialize;

use crate::{Http, Login};

const MOST: usize = 100;
/// The policy that runs a build; the others ask for a reviewer, or for a comment to be closed.
const BUILD: &str = "0609b952-1397-4640-95ec-e00a01b2c241";

pub struct Azure {
    http: Http,
    organization: String,
    project: String,
    name: String,
    /// The page of the repository on the web.
    page: String,
    /// The id of the project, which the policies want instead of its name.
    project_id: OnceLock<String>,
}

impl Azure {
    /// Azure DevOps wants the token as a password, with no name.
    pub fn new(repo: &HostedRepo, login: Login) -> Result<Self, ForgeError> {
        let parts: Vec<&str> = repo.path.split('/').collect();
        let [organization, project, name] = parts[..] else {
            return Err(ForgeError::Missing);
        };
        let token = match login {
            Login::Token(token) | Login::Named { token, .. } => token,
        };
        let login = Login::Named {
            name: String::new(),
            token,
        };
        Ok(Self {
            http: Http::new(&repo.server, login)?,
            organization: organization.to_owned(),
            project: format!("/{organization}/{project}"),
            name: name.to_owned(),
            page: format!("{}/{organization}/{project}/_git/{name}", repo.server),
            project_id: OnceLock::new(),
        })
    }

    fn pulls(&self) -> String {
        format!(
            "{}/_apis/git/repositories/{}/pullrequests",
            self.project, self.name
        )
    }

    fn project_id(&self, pull: &PullRequest) -> Result<&str, ForgeError> {
        if let Some(id) = self.project_id.get() {
            return Ok(id);
        }
        let path = format!("{}/{}?api-version=7.1", self.pulls(), pull.number);
        let read = self.http.get::<Pull>(&path)?;
        Ok(self.project_id.get_or_init(|| read.repository.project.id))
    }

    /// The path of a repository, as in the address of a remote.
    fn path(&self, place: &Place) -> String {
        format!(
            "{}/{}/{}",
            self.organization, place.project.name, place.name
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    authenticated_user: Identity,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    provider_display_name: Option<String>,
}

#[derive(Deserialize)]
struct List<T> {
    value: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    pull_request_id: u64,
    title: String,
    #[serde(default)]
    is_draft: bool,
    created_by: Author,
    source_ref_name: String,
    target_ref_name: String,
    /// Missing until Azure DevOps has tried the merge.
    last_merge_source_commit: Option<Commit>,
    repository: Place,
    fork_source: Option<Fork>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Author {
    display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    commit_id: String,
}

#[derive(Deserialize)]
struct Fork {
    repository: Option<Place>,
}

#[derive(Deserialize)]
struct Place {
    name: String,
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Evaluation {
    status: Option<String>,
    configuration: Policy,
}

#[derive(Deserialize)]
struct Policy {
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(default)]
    settings: Settings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kind {
    id: String,
    display_name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    id: u64,
    state: Option<String>,
    context: Context,
    target_url: Option<String>,
}

#[derive(Deserialize)]
struct Context {
    name: String,
}

fn branch(name: &str) -> String {
    name.strip_prefix("refs/heads/").unwrap_or(name).to_owned()
}

/// Of a policy or of a status: their words do not clash.
fn state(word: Option<&str>) -> CheckState {
    match word {
        Some("approved" | "succeeded") => CheckState::Passed,
        Some("queued" | "running" | "pending") => CheckState::Running,
        Some("rejected" | "broken" | "failed" | "error") => CheckState::Failed,
        _ => CheckState::Nothing,
    }
}

impl Forge for Azure {
    fn account(&self) -> Result<String, ForgeError> {
        let path = format!("/{}/_apis/connectionData", self.organization);
        let user = self.http.get::<Connection>(&path)?.authenticated_user;
        // A public project answers to anybody, even with a wrong token.
        match user.provider_display_name {
            Some(name) if name != "Anonymous" => Ok(name),
            _ => Err(ForgeError::SignIn),
        }
    }

    fn pull_requests(&self) -> Result<PullRequests, ForgeError> {
        // One more than is shown tells whether there are others.
        let path = format!(
            "{}?searchCriteria.status=active&$top={}&api-version=7.1",
            self.pulls(),
            MOST + 1
        );
        let mut pulls = self.http.get::<List<Pull>>(&path)?.value;
        let has_more = pulls.len() > MOST;
        pulls.truncate(MOST);
        let shown = pulls.into_iter().map(|pull| {
            let repo = match &pull.fork_source {
                Some(fork) => fork.repository.as_ref(),
                None => Some(&pull.repository),
            };
            let source = PullSource {
                repo: repo.map(|place| self.path(place)),
                branch: branch(&pull.source_ref_name),
                commit: pull
                    .last_merge_source_commit
                    .map(|commit| commit.commit_id)
                    .unwrap_or_default(),
            };
            self.project_id.get_or_init(|| pull.repository.project.id);
            PullRequest {
                number: pull.pull_request_id,
                title: pull.title,
                author: pull.created_by.display_name,
                is_draft: pull.is_draft,
                source,
                target: branch(&pull.target_ref_name),
                checks: None,
                page: format!("{}/pullrequest/{}", self.page, pull.pull_request_id),
            }
        });
        let shown = shown.collect();
        Ok(PullRequests { shown, has_more })
    }

    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError> {
        let number = pull.number;
        let policies = format!(
            "{}/_apis/policy/evaluations?artifactId=vstfs:///CodeReview/CodeReviewId/{}/{number}&api-version=7.1-preview.1",
            self.project,
            self.project_id(pull)?,
        );
        let policies = self.http.get::<List<Evaluation>>(&policies)?.value;
        let builds = policies
            .into_iter()
            .filter(|p| p.configuration.kind.id == BUILD);
        let mut checks: Vec<Check> = builds
            .map(|build| {
                let Policy { kind, settings } = build.configuration;
                let name = settings.display_name.filter(|name| !name.is_empty());
                Check {
                    name: name.or(kind.display_name).unwrap_or_default(),
                    state: state(build.status.as_deref()),
                    page: None,
                }
            })
            .collect();

        let statuses = format!("{}/{number}/statuses?api-version=7.1", self.pulls());
        let mut statuses = self.http.get::<List<Status>>(&statuses)?.value;
        // A service adds a status each time it has news: only its last one counts.
        statuses.sort_by_key(|status| std::cmp::Reverse(status.id));
        for status in statuses {
            if checks.iter().all(|check| check.name != status.context.name) {
                checks.push(Check {
                    name: status.context.name,
                    state: state(status.state.as_deref()),
                    page: status.target_url,
                });
            }
        }
        Ok(checks)
    }
}
