//! Takes away the remote branches that are gone from the server, when something is fetched.

use std::collections::BTreeMap;

use fluxio_core::CommitId;

use crate::actions::Git;
use crate::journal::GoneBranch;

const TRACKED: &str = "refs/remotes/";

/// What the settings of git say of a remote.
#[derive(Default)]
struct Known {
    /// Some of what it fetches goes among the branches or the tags of the user, as in a mirror.
    writes_elsewhere: bool,
    /// The user has said whether its branches are pruned.
    is_told: bool,
    prunes_tags: bool,
}

impl Git {
    /// The settings that make a fetch prune the remote branches, and nothing else: git would also
    /// delete the branches of a mirror. Empty when Fluxio leaves it to the settings of the user.
    pub(crate) fn prune_settings(&self) -> Vec<String> {
        if !self.env.prunes {
            return Vec::new();
        }
        let wanted = r"^(fetch\.prune|remote\..*\.(fetch|prune|prunetags))$";
        let said = self.read(&["config", "-z", "--get-regexp", wanted]);
        settings(&said.unwrap_or_default())
    }

    /// Runs what fetches, and writes in the journal which remote branches it took away.
    pub(crate) fn noting_gone<T>(&self, fetch: impl FnOnce() -> T) -> T {
        let Some(journal) = self.env.journal.as_ref().filter(|_| self.env.prunes) else {
            return fetch();
        };
        let before = self.remote_branches();
        let result = fetch();
        // What cannot be read has not gone.
        if let (Some(before), Some(after)) = (before, self.remote_branches()) {
            let gone = before
                .into_iter()
                .filter(|(name, _)| !after.contains_key(name))
                .map(|(name, commit)| GoneBranch { name, commit });
            journal.note_gone(gone.collect());
        }
        result
    }

    fn remote_branches(&self) -> Option<BTreeMap<String, CommitId>> {
        let format = "--format=%(objectname) %(refname) %(symref)";
        let said = self.read(&["for-each-ref", format, TRACKED])?;
        let branches = said.lines().filter_map(|line| {
            let mut parts = line.splitn(3, ' ');
            let (commit, name) = (parts.next()?, parts.next()?.strip_prefix(TRACKED)?);
            // `origin/HEAD` only names another one.
            let is_branch = parts.next().is_none_or(str::is_empty);
            is_branch.then(|| (name.to_owned(), CommitId::new(commit)))
        });
        Some(branches.collect())
    }
}

/// From what `git config -z --get-regexp` says: a name, a line break, its value.
fn settings(said: &str) -> Vec<String> {
    let mut remotes = BTreeMap::<&str, Known>::new();
    for entry in said.split('\0').filter(|entry| !entry.is_empty()) {
        // Without a value, a setting is on.
        let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
        let Some(rest) = key.strip_prefix("remote.") else {
            if is_on(value) {
                return Vec::new();
            }
            continue;
        };
        let Some((name, setting)) = rest.rsplit_once('.') else {
            continue;
        };
        let known = remotes.entry(name).or_default();
        match setting {
            "fetch" => known.writes_elsewhere |= leaves_the_remotes(value),
            "prune" => known.is_told = true,
            _ => known.prunes_tags = is_on(value),
        }
    }
    let mut settings = vec![
        "fetch.prune=true".to_owned(),
        "fetch.pruneTags=false".to_owned(),
    ];
    for (name, known) in remotes {
        if known.is_told || !known.writes_elsewhere && !known.prunes_tags {
            continue;
        }
        // Git would cut the name there.
        if name.contains('=') {
            return Vec::new();
        }
        settings.push(format!("remote.{name}.prune=false"));
    }
    settings
}

fn is_on(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    matches!(value.as_str(), "true" | "yes" | "on" | "1")
}

/// Whether a refspec writes outside of the remote branches.
fn leaves_the_remotes(refspec: &str) -> bool {
    let to = refspec.split_once(':').map_or("", |(_, to)| to);
    !to.is_empty() && !to.starts_with(TRACKED)
}

#[cfg(test)]
mod tests {
    use super::settings;

    const ALL: [&str; 2] = ["fetch.prune=true", "fetch.pruneTags=false"];

    #[test]
    fn only_the_remote_branches_are_pruned() {
        let usual = "remote.origin.fetch\n+refs/heads/*:refs/remotes/origin/*\0";
        assert_eq!(settings(usual), ALL);
        assert_eq!(settings(""), ALL);
        let mirror = format!("{usual}remote.my.copy.fetch\n+refs/*:refs/*\0");
        assert_eq!(settings(&mirror)[2..], ["remote.my.copy.prune=false"]);
        let tags = format!("{usual}remote.origin.prunetags\ntrue\0");
        assert_eq!(settings(&tags)[2..], ["remote.origin.prune=false"]);
    }

    #[test]
    fn what_the_user_has_said_stays() {
        assert!(settings("fetch.prune\nyes\0").is_empty());
        assert!(settings("fetch.prune\0").is_empty());
        assert_eq!(settings("fetch.prune\nfalse\0"), ALL);
        let mirror = "remote.a.fetch\n+refs/*:refs/*\0remote.a.prune\ntrue\0";
        assert_eq!(settings(mirror), ALL);
    }

    #[test]
    fn a_name_that_git_would_cut_leaves_it_to_git() {
        assert!(settings("remote.a=b.fetch\n+refs/*:refs/*\0").is_empty());
    }
}
