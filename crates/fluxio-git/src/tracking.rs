//! What the settings say of the remote branches that local ones follow.

use std::collections::BTreeSet;

use fluxio_core::{PushTarget, ReadError, RefKind, Remote, Tracking, Upstream};
use gix::remote::Direction;

use crate::convert::{backend, text};
use crate::refs;

/// One entry per local branch.
pub fn tracking(repo: &gix::Repository) -> Result<Vec<Tracking>, ReadError> {
    let remotes: BTreeSet<String> = repo.remote_names().iter().map(|n| text(n)).collect();
    let refs = refs::refs(repo)?;
    let locals = refs.iter().filter(|r| r.kind == RefKind::LocalBranch);
    locals
        .map(|local| {
            let branch = local.name.clone();
            let upstream = upstream(repo, &branch, &local.full_name, &remotes)?;
            let push = push_target(repo, &branch, upstream.as_ref(), &remotes);
            Ok(Tracking {
                branch,
                upstream,
                push,
            })
        })
        .collect()
}

/// The remotes that have an address, by name.
pub fn remotes(repo: &gix::Repository) -> Vec<Remote> {
    let config = repo.config_snapshot();
    let all = |name: &str, key: &str| -> Vec<String> {
        let values = config.plumbing().strings(&format!("remote.{name}.{key}"));
        let values = values.unwrap_or_default().into_iter();
        let values = values.map(|value| text(value.as_ref()));
        values.filter(|value| !value.is_empty()).collect()
    };
    let names: BTreeSet<String> = repo.remote_names().iter().map(|n| text(n)).collect();
    let remotes = names.into_iter().map(|name| Remote {
        addresses: all(&name, "url"),
        push_addresses: all(&name, "pushurl"),
        default_branch: default_branch(repo, &name),
        name,
    });
    // One without an address only holds settings, often those of the user for any "origin".
    remotes
        .filter(|r| !r.addresses.is_empty() || !r.push_addresses.is_empty())
        .collect()
}

/// The branch the HEAD kept for a remote is on.
fn default_branch(repo: &gix::Repository, remote: &str) -> Option<String> {
    let folder = format!("refs/remotes/{remote}/");
    let head = repo.find_reference(&format!("{folder}HEAD")).ok()?;
    let name = text(head.target().try_name()?.as_bstr());
    Some(name.strip_prefix(&folder)?.to_owned())
}

/// The followed branch; a local one that is followed does not count.
fn upstream(
    repo: &gix::Repository,
    branch: &str,
    full_name: &str,
    remotes: &BTreeSet<String>,
) -> Result<Option<Upstream>, ReadError> {
    let remote = setting(repo, &format!("branch.{branch}.remote"));
    let Some(remote) = remote.filter(|remote| remotes.contains(remote)) else {
        return Ok(None);
    };
    let name: gix::refs::FullName = full_name.try_into().map_err(backend)?;
    let there = repo.branch_remote_ref_name(name.as_ref(), Direction::Fetch);
    let here = repo.branch_remote_tracking_ref_name(name.as_ref(), Direction::Fetch);
    // A setting git could not use either is the same as none.
    let (Some(Ok(there)), Some(Ok(here))) = (there, here) else {
        return Ok(None);
    };
    Ok(Some(Upstream {
        remote,
        name: text(here.shorten()),
        full_name: text(here.as_bstr()),
        branch: text(there.shorten()),
    }))
}

/// Where git would push the branch, or would tell the user to.
fn push_target(
    repo: &gix::Repository,
    branch: &str,
    upstream: Option<&Upstream>,
    remotes: &BTreeSet<String>,
) -> Option<PushTarget> {
    let chosen = [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".into(),
    ];
    let chosen = chosen.iter().find_map(|key| setting(repo, key));
    let remote = chosen
        .filter(|remote| remotes.contains(remote))
        .or_else(|| upstream.map(|upstream| upstream.remote.clone()))
        .or_else(|| remotes.get("origin").or(remotes.first()).cloned())?;
    let to = |branch: &str, follow| {
        Some(PushTarget {
            remote: remote.clone(),
            branch: branch.to_owned(),
            follow,
        })
    };
    let Some(upstream) = upstream else {
        return to(branch, true);
    };
    if upstream.remote != remote {
        return to(branch, false);
    }
    // A branch started from origin/main follows it, but is rarely meant to go there.
    let wanted = setting(repo, "push.default");
    let wanted = matches!(wanted.as_deref(), Some("upstream" | "tracking"));
    match upstream.branch == branch || wanted {
        true => to(&upstream.branch, false),
        false => to(branch, true),
    }
}

fn setting(repo: &gix::Repository, key: &str) -> Option<String> {
    let config = repo.config_snapshot();
    config.string(key).map(|value| text(value.as_ref()))
}
