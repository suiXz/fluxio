//! The services that host repositories, each behind the `Forge` of `fluxio-core`.
//!
//! Nothing here runs, and nothing is asked, until the user signs in to a service.

mod azure;
mod bitbucket;
mod gitea;
mod github;
mod gitlab;
mod graphql;
mod http;
mod pages;
mod sign_in;
mod tokens;

use fluxio_core::{Forge, ForgeError, HostedRepo, Service};

pub use http::{Http, Login, MAX_ANSWER};
pub use sign_in::{Browser, Invitation, Reply, Session};
pub use tokens::{Right, rights, token_page};

/// Talks to `service` about `repo`. Nothing is asked yet.
pub fn open(
    service: Service,
    repo: &HostedRepo,
    login: Login,
) -> Result<Box<dyn Forge>, ForgeError> {
    Ok(match service {
        Service::GitHub => Box::new(github::GitHub::new(repo, login)?),
        Service::GitLab => Box::new(gitlab::GitLab::new(repo, login)?),
        Service::Bitbucket => Box::new(bitbucket::Bitbucket::new(repo, login)?),
        Service::Gitea => Box::new(gitea::Gitea::new(repo, login)?),
        Service::AzureDevOps => Box::new(azure::Azure::new(repo, login)?),
    })
}
