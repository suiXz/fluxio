//! Where the pull requests of a repository are, and which branches they come from.

use std::collections::HashMap;

use fluxio_core::{CheckState, GitRef, HostedRepo, PullRequest, RefKind, Remote, Service};

use super::branch_state::BranchState;
use crate::accounts::{Account, home_of};

/// The repository that receives the pull requests: the one that forks come from, if it is followed.
pub fn main_remote(remotes: &[Remote]) -> Option<&Remote> {
    let named = |name: &str| remotes.iter().find(|remote| remote.name == name);
    named("upstream")
        .or_else(|| named("origin"))
        .or(remotes.first())
}

/// Where a remote is on the web.
pub fn hosted(remote: &Remote) -> Option<HostedRepo> {
    HostedRepo::of_address(remote.address()?)
}

/// The service of a repository and the account of the user there. A server that only the user knows
/// has the service that they signed in to.
pub fn place_of<'a>(
    repo: &HostedRepo,
    accounts: &'a [Account],
) -> (Option<Service>, Option<&'a Account>) {
    let mut found = accounts.iter().filter_map(|account| {
        let service = Service::from_code(&account.service)?;
        (home_of(service, repo) == account.home).then_some((service, account))
    });
    match found.next() {
        Some((service, account)) => (Some(service), Some(account)),
        None => (repo.service(), None),
    }
}

/// What a service writes before the number of a pull request.
pub fn number_text(service: Service, number: u64) -> String {
    match service {
        Service::GitLab | Service::AzureDevOps => format!("!{number}"),
        _ => format!("#{number}"),
    }
}

/// The ones of `me` first, otherwise in the order of the service.
pub fn mine_first(pulls: &mut [PullRequest], me: &str) {
    pulls.sort_by_key(|pull| pull.author != me);
}

/// Whether a pull request has what the filter of the panel looks for.
pub fn has_text(pull: &PullRequest, number: &str, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    let texts = [number, &pull.title, &pull.author, &pull.source.branch];
    texts
        .iter()
        .any(|text| text.to_lowercase().contains(&filter))
}

/// The pull request of a branch, as its label says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullMark {
    /// Its place in the list.
    pub index: usize,
    /// The service has a commit that the last fetch did not bring.
    pub is_behind: bool,
}

/// The pull request of each branch that has one, by full name of the branch.
pub fn marks(
    pulls: &[PullRequest],
    remotes: &[Remote],
    refs: &[GitRef],
    branches: &HashMap<String, BranchState>,
) -> HashMap<String, PullMark> {
    let places: Vec<(&str, HostedRepo)> = remotes
        .iter()
        .filter_map(|remote| Some((remote.name.as_str(), hosted(remote)?)))
        .collect();
    let mut marks = HashMap::new();
    for git_ref in refs {
        let RefKind::RemoteBranch { remote } = &git_ref.kind else {
            continue;
        };
        let branch = git_ref.name.strip_prefix(remote.as_str());
        let branch = branch.and_then(|name| name.strip_prefix('/'));
        let repo = places.iter().find(|(name, _)| name == remote);
        let (Some(branch), Some((_, repo))) = (branch, repo) else {
            continue;
        };
        let is_its = |pull: &PullRequest| pull.source.is(&repo.path, branch);
        if let Some(index) = pulls.iter().position(is_its) {
            let is_behind = !pulls[index].source.is_at(&git_ref.target.to_string());
            marks.insert(git_ref.full_name.clone(), PullMark { index, is_behind });
        }
    }
    // A local branch has the one of the branch it follows.
    for git_ref in refs.iter().filter(|r| r.kind == RefKind::LocalBranch) {
        let followed = branches.get(&git_ref.name);
        let followed = followed.and_then(|state| state.tracking.upstream.as_ref());
        let mark = followed.and_then(|upstream| marks.get(&upstream.full_name));
        if let Some(mark) = mark.cloned() {
            marks.insert(git_ref.full_name.clone(), mark);
        }
    }
    marks
}

/// What needs a look comes first.
pub fn rank(state: CheckState) -> u8 {
    match state {
        CheckState::Failed => 0,
        CheckState::Running => 1,
        CheckState::Passed => 2,
        CheckState::Nothing | CheckState::Hidden => 3,
    }
}
