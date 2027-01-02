//! Where each service makes a token, and what the token has to allow.

use fluxio_core::{HostedRepo, Service};

/// Something that a token allows, in the words of the page that makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Right {
    pub name: &'static str,
    /// Otherwise, only reading.
    pub writes: bool,
}

const fn reads(name: &'static str) -> Right {
    Right {
        name,
        writes: false,
    }
}

const fn writes(name: &'static str) -> Right {
    Right { name, writes: true }
}

/// The least that Fluxio can do its work with.
pub fn rights(service: Service) -> &'static [Right] {
    const GITHUB: &[Right] = &[
        writes("Pull requests"),
        writes("Contents"),
        reads("Issues"),
        reads("Actions"),
        reads("Commit statuses"),
    ];
    const GITLAB: &[Right] = &[writes("api")];
    // The right to write does not hold the right to read there.
    const BITBUCKET: &[Right] = &[
        reads("read:repository:bitbucket"),
        writes("write:repository:bitbucket"),
        reads("read:pullrequest:bitbucket"),
        writes("write:pullrequest:bitbucket"),
    ];
    const GITEA: &[Right] = &[writes("repository"), reads("issue"), reads("user")];
    const AZURE: &[Right] = &[writes("Code"), reads("Build"), reads("Work Items")];
    match service {
        Service::GitHub => GITHUB,
        Service::GitLab => GITLAB,
        Service::Bitbucket => BITBUCKET,
        Service::Gitea => GITEA,
        Service::AzureDevOps => AZURE,
    }
}

/// The page that makes a token for `repo`, filled in when the service can.
pub fn token_page(service: Service, repo: &HostedRepo) -> String {
    let server = &repo.server;
    match service {
        Service::GitHub => format!(
            "{server}/settings/personal-access-tokens/new?name=Fluxio\
             &pull_requests=write&contents=write&issues=read&actions=read&statuses=read"
        ),
        Service::GitLab => {
            format!("{server}/-/user_settings/personal_access_tokens?name=Fluxio&scopes=api")
        }
        Service::Bitbucket => {
            "https://id.atlassian.com/manage-profile/security/api-tokens".to_owned()
        }
        Service::Gitea => format!("{server}/user/settings/applications"),
        Service::AzureDevOps => {
            let organization = repo.path.split('/').next().unwrap_or_default();
            format!("{server}/{organization}/_usersSettings/tokens")
        }
    }
}
