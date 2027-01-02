//! Gitea and Forgejo, which answer the same, on any server.

use fluxio_core::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
};
use serde::Deserialize;

use crate::pages::in_pages;
use crate::{Http, Login};

pub struct Gitea {
    http: Http,
    repo: String,
}

impl Gitea {
    pub fn new(repo: &HostedRepo, login: Login) -> Result<Self, ForgeError> {
        Ok(Self {
            http: Http::new(format!("{}/api/v1", repo.server), login)?,
            repo: format!("/repos/{}", repo.path),
        })
    }
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Pull {
    number: u64,
    title: String,
    /// Older servers only say it in the title.
    #[serde(default)]
    draft: bool,
    html_url: String,
    user: Option<User>,
    head: End,
    base: End,
}

#[derive(Deserialize)]
struct End {
    #[serde(rename = "ref")]
    branch: String,
    sha: String,
    repo: Option<Place>,
}

#[derive(Deserialize)]
struct Place {
    full_name: String,
}

#[derive(Deserialize)]
struct Combined {
    /// `null` when nothing was ever said of the commit.
    statuses: Option<Vec<Status>>,
}

#[derive(Deserialize)]
struct Status {
    context: String,
    status: String,
    target_url: Option<String>,
}

impl From<Pull> for PullRequest {
    fn from(pull: Pull) -> Self {
        let start = pull.title.get(..4).unwrap_or_default();
        let is_marked = start.eq_ignore_ascii_case("wip:") || start.eq_ignore_ascii_case("[wip");
        PullRequest {
            number: pull.number,
            author: pull.user.map(|user| user.login).unwrap_or_default(),
            is_draft: pull.draft || is_marked,
            title: pull.title,
            source: PullSource {
                repo: pull.head.repo.map(|place| place.full_name),
                branch: pull.head.branch,
                commit: pull.head.sha,
            },
            target: pull.base.branch,
            checks: None,
            page: pull.html_url,
        }
    }
}

impl Forge for Gitea {
    fn account(&self) -> Result<String, ForgeError> {
        Ok(self.http.get::<User>("/user")?.login)
    }

    fn pull_requests(&self) -> Result<PullRequests, ForgeError> {
        in_pages(|page, size| {
            let path = format!(
                "{}/pulls?state=open&sort=recentupdate&limit={size}&page={page}",
                self.repo
            );
            let (read, total) = self.http.get_counted::<Vec<Pull>>(&path)?;
            let pulls: Vec<_> = read.into_iter().map(PullRequest::from).collect();
            Ok((pulls, total))
        })
    }

    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError> {
        let path = format!("{}/commits/{}/status", self.repo, pull.source.commit);
        let statuses = self.http.get::<Combined>(&path)?.statuses;
        let checks = statuses.into_iter().flatten().map(|status| Check {
            name: status.context,
            state: match status.status.as_str() {
                "success" => CheckState::Passed,
                "pending" => CheckState::Running,
                "skipped" | "warning" => CheckState::Nothing,
                _ => CheckState::Failed,
            },
            // Its own runner gives a path on the same server, which is left out.
            page: status
                .target_url
                .filter(|page| page.starts_with("https://")),
        });
        Ok(checks.collect())
    }
}
