//! Sends tags, and reads what git says of a push.

use std::sync::atomic::AtomicBool;

use super::{Git, GitAction, GitFailure, GitProblem, check_names};

/// What a push did, by tag or branch name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushReport {
    /// Created or moved on the remote.
    pub sent: Vec<String>,
    /// Already there as they are here.
    pub already: Vec<String>,
    pub deleted: Vec<String>,
    /// Asked to be deleted, but the remote did not have them.
    pub absent: Vec<String>,
}

impl Git {
    /// Sends tags, or deletes one on the remote, and says what happened to each.
    pub fn push_report(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<PushReport, GitFailure> {
        check_names(action)?;
        self.told(action, |git| git.push_tags(action, cancelled))
    }

    pub(super) fn push_tags(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<PushReport, GitFailure> {
        let mut command = self.command();
        command.args(action.args()).args(action.last_args());
        match self.launch_output(&mut command, None, cancelled, true) {
            Ok(said) => {
                let mut report = push_report(&said[1]);
                // A remote on disk deletes a missing ref with only a warning.
                if said[0].contains("non-existent ref") {
                    report.absent.append(&mut report.deleted);
                }
                Ok(report)
            }
            Err(failure) if is_rejected(&failure.message) => {
                Err(GitProblem::TagExistsOnRemote.into())
            }
            Err(failure) => match action {
                GitAction::DeleteRemoteTag { name, .. }
                    if failure.message.contains("remote ref does not exist") =>
                {
                    Ok(PushReport {
                        absent: vec![name.clone()],
                        ..Default::default()
                    })
                }
                _ => Err(failure),
            },
        }
    }
}

/// Reads the lines of `git push --porcelain`: a flag, a tab, `from:to`, a tab, a summary.
fn push_report(output: &str) -> PushReport {
    let mut report = PushReport::default();
    for line in output.lines() {
        let mut parts = line.split('\t');
        let (Some(flag), Some(refs)) = (parts.next(), parts.next()) else {
            continue;
        };
        let to = refs.rsplit(':').next().unwrap_or(refs);
        let name = short_ref(to).to_owned();
        match flag {
            "*" | "+" | " " => report.sent.push(name),
            "=" => report.already.push(name),
            "-" => report.deleted.push(name),
            _ => {}
        }
    }
    report
}

/// A ref name without `refs/tags/` or `refs/heads/`.
pub(super) fn short_ref(full_name: &str) -> &str {
    ["refs/tags/", "refs/heads/"]
        .iter()
        .find_map(|prefix| full_name.strip_prefix(prefix))
        .unwrap_or(full_name)
}

/// Whether a push was refused for the commits it would lose; these words are never translated.
pub(super) fn is_rejected(message: &str) -> bool {
    let refused = |line: &str| line.starts_with("!\t") && line.contains("\t[rejected]");
    message.lines().any(refused)
}
