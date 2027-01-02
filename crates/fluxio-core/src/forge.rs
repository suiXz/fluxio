//! Services that host repositories: where a repository is, its pull requests and their checks.

use std::time::Duration;

/// A service that Fluxio can talk to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    GitHub,
    GitLab,
    Bitbucket,
    /// Forgejo too, which answers the same.
    Gitea,
    AzureDevOps,
}

impl Service {
    pub const ALL: [Self; 5] = [
        Self::GitHub,
        Self::GitLab,
        Self::Bitbucket,
        Self::Gitea,
        Self::AzureDevOps,
    ];

    /// What the files of Fluxio call it.
    pub fn code(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
            Self::Bitbucket => "bitbucket",
            Self::Gitea => "gitea",
            Self::AzureDevOps => "azure-devops",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.code() == code)
    }

    /// Its own name, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::Bitbucket => "Bitbucket",
            Self::Gitea => "Gitea / Forgejo",
            Self::AzureDevOps => "Azure DevOps",
        }
    }

    /// The service of a well-known server; only the user can tell for the server of a company.
    pub fn of_server(server: &str) -> Option<Self> {
        let host = server.split("://").nth(1)?;
        match host {
            "github.com" => Some(Self::GitHub),
            "gitlab.com" => Some(Self::GitLab),
            "bitbucket.org" => Some(Self::Bitbucket),
            "codeberg.org" | "gitea.com" => Some(Self::Gitea),
            "dev.azure.com" => Some(Self::AzureDevOps),
            _ => None,
        }
    }
}

/// Where a repository is on the web, from the address of a remote.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostedRepo {
    /// `https://github.com`, with no slash at the end.
    pub server: String,
    /// `team/parser`; `organization/project/repository` for Azure DevOps.
    pub path: String,
}

impl HostedRepo {
    /// Reads `https://…`, `ssh://…` and `git@host:…`; `None` for a folder or anything else.
    pub fn of_address(address: &str) -> Option<Self> {
        let address = address.trim();
        let (scheme, host, path) = match address.split_once("://") {
            Some((scheme, rest)) => {
                let (authority, path) = rest.split_once('/')?;
                let host = authority.rsplit('@').next()?;
                match scheme {
                    "https" | "http" => (scheme, host, path),
                    // The port is the one of SSH, which says nothing of the web.
                    "ssh" | "git+ssh" => ("https", host.split(':').next()?, path),
                    _ => return None,
                }
            }
            None => {
                let (authority, path) = address.split_once(':')?;
                let (_, host) = authority.rsplit_once('@')?;
                if host.contains(['/', '\\']) {
                    return None;
                }
                ("https", host, path)
            }
        };
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let host = host.to_lowercase();
        let (host, path) = match host.as_str() {
            "ssh.github.com" => ("github.com".into(), path.to_owned()),
            "altssh.gitlab.com" => ("gitlab.com".into(), path.to_owned()),
            "altssh.bitbucket.org" => ("bitbucket.org".into(), path.to_owned()),
            "dev.azure.com" | "ssh.dev.azure.com" | "vs-ssh.visualstudio.com" => {
                ("dev.azure.com".into(), azure_path(None, path)?)
            }
            _ => match host.strip_suffix(".visualstudio.com") {
                Some(organization) => (
                    "dev.azure.com".into(),
                    azure_path(Some(organization), path)?,
                ),
                None => (host, path.to_owned()),
            },
        };
        let is_whole = !host.is_empty()
            && path.contains('/')
            && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
            && !path.contains(|c: char| matches!(c, '?' | '#' | '\\') || c.is_whitespace());
        is_whole.then(|| Self {
            server: format!("{scheme}://{host}"),
            path,
        })
    }

    pub fn service(&self) -> Option<Service> {
        Service::of_server(&self.server)
    }
}

/// `organization/project/repository`, from every form that Azure DevOps gives.
fn azure_path(organization: Option<&str>, path: &str) -> Option<String> {
    let parts: Vec<&str> = organization
        .into_iter()
        .chain(path.split('/'))
        .filter(|part| !matches!(*part, "v3" | "_git" | "DefaultCollection"))
        .collect();
    match parts[..] {
        [organization, project, repository] => {
            Some(format!("{organization}/{project}/{repository}"))
        }
        // A project has one repository of its own name, and its address says it once.
        [organization, project] => Some(format!("{organization}/{project}/{project}")),
        _ => None,
    }
}

/// An open pull request, or merge request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub is_draft: bool,
    pub source: PullSource,
    /// The branch it goes to.
    pub target: String,
    /// `None` when the service only tells it one pull request at a time.
    pub checks: Option<CheckState>,
    /// Its page on the web.
    pub page: String,
}

/// Where the commits of a pull request come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullSource {
    /// The path of the repository, or of the fork; `None` once it is deleted.
    pub repo: Option<String>,
    pub branch: String,
    /// Its last commit for the service; some services cut it short.
    pub commit: String,
}

impl PullSource {
    /// Two forks may have a branch of the same name: the repository counts too.
    pub fn is(&self, repo: &str, branch: &str) -> bool {
        let same_repo = self.repo.as_deref();
        same_repo.is_some_and(|own| own.eq_ignore_ascii_case(repo)) && self.branch == branch
    }

    /// Whether `commit`, in full, is the last one the service knows.
    pub fn is_at(&self, commit: &str) -> bool {
        self.commit.len() >= 7 && commit.starts_with(&self.commit)
    }
}

/// The open pull requests, the last changed first when the service can sort them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequests {
    pub shown: Vec<PullRequest>,
    /// Whether the service has others, which are not read.
    pub has_more: bool,
}

/// What a check says, or all of them together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Passed,
    Running,
    Failed,
    /// Nothing ran, or it does not count.
    Nothing,
    /// The account may not read it.
    Hidden,
}

impl CheckState {
    /// One state for all: a failure is said at once, even while others run.
    pub fn of_all(states: impl IntoIterator<Item = CheckState>) -> Self {
        let rank = |state: &CheckState| match state {
            Self::Nothing => 0,
            Self::Hidden => 1,
            Self::Passed => 2,
            Self::Running => 3,
            Self::Failed => 4,
        };
        states.into_iter().max_by_key(rank).unwrap_or(Self::Nothing)
    }
}

/// One check of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub state: CheckState,
    pub page: Option<String>,
}

/// Talks to the service of one repository. Each call waits for the network.
pub trait Forge: Send + Sync {
    /// The name of the account, which proves that the service knows it.
    fn account(&self) -> Result<String, ForgeError>;
    fn pull_requests(&self) -> Result<PullRequests, ForgeError>;
    fn checks(&self, pull: &PullRequest) -> Result<Vec<Check>, ForgeError>;
}

/// Why a service did not answer as hoped.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ForgeError {
    #[error("cannot reach the server: {0}")]
    Unreachable(String),
    /// The token is wrong, or too old.
    #[error("the account is not known")]
    SignIn,
    /// The account is known, but may not do this.
    #[error("not allowed")]
    Forbidden,
    /// Many services say this of what the account may not see.
    #[error("not found")]
    Missing,
    /// Too many requests: the service may say how long to wait.
    #[error("too many requests")]
    Busy(Option<Duration>),
    /// The answer is not one that Fluxio understands.
    #[error("unexpected answer: {0}")]
    Unexpected(String),
}
