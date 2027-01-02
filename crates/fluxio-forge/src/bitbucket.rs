//! Bitbucket Cloud. The Bitbucket of a company has another API, and is not read.

use fluxio_core::{
    Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, PullRequests, PullSource,
};
use serde::Deserialize;

use crate::pages::in_pages;
use crate::{Http, Login};

/// Only what is shown: an answer is ten times longer without it.
const FIELDS: &str = "size,values.id,values.title,values.draft,values.author.display_name,\
    values.links.html.href,values.source.branch.name,values.source.commit.hash,\
    values.source.repository.full_name,values.destination.branch.name";

pub struct Bitbucket {
    http: Http,
    /// What Bitbucket calls the account when it has nothing better.
    name: String,
    repo: String,
}

impl Bitbucket {
    /// Bitbucket wants the e-mail address of the account with the token.
    pub fn new(repo: &HostedRepo, login: Login) -> Result<Self, ForgeError> {
        let base = match repo.server.as_str() {
            "https://bitbucket.org" => "https://api.bitbucket.org",
            server => server,
        };
        let name = match &login {
            Login::Named { name, .. } => name.clone(),
            Login::Token(_) => String::new(),
        };
        Ok(Self {
            http: Http::new(base, login)?,
            name,
            repo: format!("/2.0/repositories/{}", repo.path),
        })
    }
}

#[derive(Deserialize)]
struct Page<T> {
    #[serde(default)]
    size: usize,
    values: Vec<T>,
}

#[derive(Deserialize)]
struct Pull {
    id: u64,
    title: String,
    #[serde(default)]
    draft: bool,
    author: Option<Author>,
    links: Links,
    source: End,
    destination: End,
}

#[derive(Deserialize)]
struct Author {
    display_name: String,
}

#[derive(Deserialize)]
struct Links {
    html: Link,
}

#[derive(Deserialize)]
struct Link {
    href: String,
}

#[derive(Deserialize)]
struct End {
    branch: Branch,
    commit: Option<Commit>,
    repository: Option<Place>,
}

#[derive(Deserialize)]
struct Branch {
    name: String,
}

#[derive(Deserialize)]
struct Commit {
    hash: String,
}

#[derive(Deserialize)]
struct Place {
    full_name: String,
}

#[derive(Deserialize)]
struct Status {
    key: String,
    name: Option<String>,
    state: String,
    url: Option<String>,
}

impl From<Pull> for PullRequest {
    fn from(pull: Pull) -> Self {
        PullRequest {
            number: pull.id,
            title: pull.title,
            author: pull.author.map(|a| a.display_name).unwrap_or_default(),
            is_draft: pull.draft,
            source: PullSource {
                repo: pull.source.repository.map(|place| place.full_name),
                branch: pull.source.branch.name,
                commit: pull.source.commit.map(|c| c.hash).unwrap_or_default(),
            },
            target: pull.destination.branch.name,
            checks: None,
            page: pull.links.html.href,
        }
    }
}

impl Forge for Bitbucket {
    /// The tokens that Fluxio asks for may not read the account: the repository proves as much.
    fn account(&self) -> Result<String, ForgeError> {
        let path = format!("{}?fields=full_name", self.repo);
        self.http.get::<Place>(&path)?;
        Ok(self.name.clone())
    }

    fn pull_requests(&self) -> Result<PullRequests, ForgeError> {
        in_pages(|page, size| {
            let path = format!(
                "{}/pullrequests?state=OPEN&sort=-updated_on&pagelen={size}&page={page}&fields={FIELDS}",
                self.repo
            );
            let read = self.http.get::<Page<Pull>>(&path)?;
            let pulls = read.values.into_iter().map(PullRequest::from);
            Ok((pulls.collect(), read.size))
        })
    }

    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError> {
        let path = format!(
            "{}/pullrequests/{}/statuses?pagelen=100",
            self.repo, pull.number
        );
        let read = self.http.get::<Page<Status>>(&path)?;
        let checks = read.values.into_iter().map(|status| Check {
            name: status.name.unwrap_or(status.key),
            state: match status.state.as_str() {
                "SUCCESSFUL" => CheckState::Passed,
                "INPROGRESS" => CheckState::Running,
                _ => CheckState::Failed,
            },
            page: status.url,
        });
        Ok(checks.collect())
    }
}
