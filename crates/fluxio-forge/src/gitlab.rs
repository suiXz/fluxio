//! GitLab, on gitlab.com or on the server of a company.

use fluxio_core::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
};
use serde::Deserialize;
use serde_json::json;

use crate::graphql::{self, Nodes};
use crate::{Http, Login};

const API: &str = "/api/graphql";

const LIST: &str = "query($path: ID!) { project(fullPath: $path) {
  mergeRequests(state: opened, first: 100, sort: UPDATED_DESC) { count nodes {
    iid title draft webUrl author { username } sourceBranch targetBranch diffHeadSha
    sourceProject { fullPath } headPipeline { status } } } } }";

const CHECKS: &str = "query($path: ID!, $number: String!) { project(fullPath: $path) {
  mergeRequest(iid: $number) { headPipeline { jobs(first: 100, retried: false) {
    nodes { name status allowFailure webPath } } } } } }";

pub struct GitLab {
    http: Http,
    repo: HostedRepo,
}

impl GitLab {
    pub fn new(repo: &HostedRepo, login: Login) -> Result<Self, ForgeError> {
        let http = Http::new(&repo.server, login)?;
        let repo = repo.clone();
        Ok(Self { http, repo })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Viewer {
    current_user: Option<User>,
}

#[derive(Deserialize)]
struct User {
    username: String,
}

/// GitLab says nothing more of a project that the account may not see.
#[derive(Deserialize)]
struct Root<T> {
    project: Option<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    /// Missing when the project has them turned off.
    merge_requests: Option<MergeRequests>,
}

#[derive(Deserialize)]
struct MergeRequests {
    count: usize,
    #[serde(flatten)]
    list: Nodes<MergeRequest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeRequest {
    iid: String,
    title: String,
    draft: bool,
    web_url: Option<String>,
    author: Option<User>,
    source_branch: String,
    target_branch: String,
    diff_head_sha: Option<String>,
    source_project: Option<Place>,
    head_pipeline: Option<Pipeline>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Place {
    full_path: String,
}

#[derive(Deserialize)]
struct Pipeline {
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OneMerge {
    merge_request: Option<WithJobs>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithJobs {
    head_pipeline: Option<Jobs>,
}

#[derive(Deserialize)]
struct Jobs {
    jobs: Option<Nodes<Job>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    name: Option<String>,
    status: Option<String>,
    allow_failure: bool,
    web_path: Option<String>,
}

fn state(status: &str) -> CheckState {
    match status {
        "SUCCESS" => CheckState::Passed,
        "FAILED" | "CANCELED" => CheckState::Failed,
        // Someone has to start it by hand: it would never be over.
        "SKIPPED" | "MANUAL" => CheckState::Nothing,
        _ => CheckState::Running,
    }
}

impl Forge for GitLab {
    fn account(&self) -> Result<String, ForgeError> {
        let query = "{ currentUser { username } }";
        let read = graphql::ask::<Viewer>(&self.http, API, query, json!({}))?;
        let user = read.data.current_user.ok_or(ForgeError::SignIn)?;
        Ok(user.username)
    }

    fn pull_requests(&self) -> Result<PullRequests, ForgeError> {
        let variables = json!({ "path": self.repo.path });
        let read = graphql::ask::<Root<Project>>(&self.http, API, LIST, variables)?;
        let project = read.data.project.ok_or(ForgeError::Missing)?;
        let Some(merges) = project.merge_requests else {
            return Ok(PullRequests::default());
        };
        let has_more = merges.count > merges.list.nodes.len();
        let shown = merges.list.into_items().filter_map(|merge| {
            let number = merge.iid.parse().ok()?;
            let Self { repo, .. } = self;
            Some(PullRequest {
                number,
                title: merge.title,
                author: merge.author.map(|a| a.username).unwrap_or_default(),
                is_draft: merge.draft,
                source: PullSource {
                    repo: merge.source_project.map(|place| place.full_path),
                    branch: merge.source_branch,
                    commit: merge.diff_head_sha.unwrap_or_default(),
                },
                target: merge.target_branch,
                checks: Some(match merge.head_pipeline {
                    Some(pipeline) => state(&pipeline.status),
                    None => CheckState::Nothing,
                }),
                page: merge.web_url.unwrap_or_else(|| {
                    format!("{}/{}/-/merge_requests/{number}", repo.server, repo.path)
                }),
            })
        });
        let shown = shown.collect();
        Ok(PullRequests { shown, has_more })
    }

    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError> {
        let variables = json!({ "path": self.repo.path, "number": pull.number.to_string() });
        let read = graphql::ask::<Root<OneMerge>>(&self.http, API, CHECKS, variables)?;
        let project = read.data.project.ok_or(ForgeError::Missing)?;
        let merge = project.merge_request.ok_or(ForgeError::Missing)?;
        let jobs = merge.head_pipeline.and_then(|pipeline| pipeline.jobs);
        let checks = jobs.into_iter().flat_map(Nodes::into_items).map(|job| {
            let state = match job.status.as_deref().map_or(CheckState::Nothing, state) {
                CheckState::Failed if job.allow_failure => CheckState::Nothing,
                state => state,
            };
            let page = job.web_path;
            Check {
                name: job.name.unwrap_or_default(),
                state,
                page: page.map(|path| format!("{}{path}", self.repo.server)),
            }
        });
        Ok(checks.collect())
    }
}
