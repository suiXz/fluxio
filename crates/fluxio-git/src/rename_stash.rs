//! Gives a stash another name. Git has no command for it: its commit is made again with the new
//! name, and takes the same place in the list.

use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use crate::actions::{Git, GitFailure, GitProblem};

impl Git {
    /// Renames a stash. The new ones are in the list before any old one leaves it: a stop halfway
    /// leaves some twice, and loses none.
    pub(crate) fn rename_stash(&self, stash: &CommitId, name: &str) -> Result<(), GitFailure> {
        let list = self.read(&["stash", "list", "--format=%H %gs"]);
        let list = list.unwrap_or_default();
        let list: Vec<(&str, &str)> = list.lines().filter_map(|l| l.split_once(' ')).collect();
        let place = list.iter().position(|(id, _)| *id == stash.as_str());
        let place = place.ok_or(GitProblem::StashGone)?;
        let renamed = self.renamed_stash(stash, name)?;
        if renamed == *stash {
            return Ok(());
        }
        let above = &list[..place];
        let run = |args: &[&str]| {
            let mut command = self.command();
            self.launch(command.args(args), None, &AtomicBool::new(false))
        };
        let message = stash_message(list[place].1, name);
        run(&["stash", "store", "--message", &message, renamed.as_str()])?;
        for (id, message) in above.iter().rev() {
            run(&["stash", "store", "--message", message, id])?;
        }
        // The old ones, from the newest: each takes the number of the one before.
        let number = place + 1;
        let entry = format!("stash@{{{number}}}");
        for (id, _) in &list[..=place] {
            if self.read(&["rev-parse", &entry]).as_deref() != Some(id) {
                return Err(GitProblem::StashGone.into());
            }
            run(&["stash", "drop", "--quiet", &entry])?;
        }
        Ok(())
    }

    /// The commit of a stash with another name, written in the objects of git. The same name gives
    /// the same commit.
    pub(crate) fn renamed_stash(
        &self,
        stash: &CommitId,
        name: &str,
    ) -> Result<CommitId, GitFailure> {
        let mut command = self.command();
        command.args(["cat-file", "commit", stash.as_str()]);
        let commit = command.stderr(Stdio::null()).output();
        let commit = commit.map_err(|err| GitFailure {
            message: err.to_string(),
            ..Default::default()
        })?;
        let commit = commit.stdout;
        let end = commit.windows(2).position(|two| two == b"\n\n");
        let (header, message) = commit.split_at(end.ok_or(GitProblem::StashGone)?);
        let message = String::from_utf8_lossy(&message[2..]);
        let ending = if message.ends_with('\n') { "\n" } else { "" };
        let message = format!("{}{ending}", stash_message(message.trim_end(), name));
        let commit = [header, b"\n\n", message.as_bytes()].concat();
        let mut command = self.command();
        command.args(["hash-object", "-t", "commit", "-w", "--stdin"]);
        let never = AtomicBool::new(false);
        let [_, id] = self.launch_output(&mut command, Some(commit), &never, true)?;
        Ok(CommitId::new(id.trim()))
    }
}

/// The message of a stash under a new name, on the branch the old message says.
fn stash_message(old: &str, name: &str) -> String {
    let branch = ["On ", "WIP on "]
        .iter()
        .find_map(|start| old.strip_prefix(start))
        .and_then(|rest| rest.split_once(": "));
    match branch {
        Some((branch, _)) => format!("On {branch}: {name}"),
        None => name.to_owned(),
    }
}
