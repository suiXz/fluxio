//! Resolving whole files in conflict, and putting them back in conflict: git keeps the versions of
//! a resolved file until the commit.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use crate::actions::{Git, GitAction, GitFailure, GitProblem, GitStage};

/// How a file that was in conflict was resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Deleted,
    /// One version, whole.
    Kept(GitStage),
    /// Something else than one version: work that is nowhere else.
    Own,
}

/// A file that was in conflict, whose versions git still has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub path: String,
    pub outcome: Outcome,
}

const SUBMODULE: &str = "160000";

/// The versions of one file, as git writes them: their mode and id, for base, ours and theirs.
type Versions = [Option<(String, String)>; 3];

/// Reads the lines `mode id stage<tab>path` that git ends with a zero byte.
fn entries(listed: &str) -> impl Iterator<Item = (&str, &str, usize, &str)> {
    listed.split('\0').filter_map(|line| {
        let (facts, path) = line.split_once('\t')?;
        let mut facts = facts.split(' ');
        let (mode, id) = (facts.next()?, facts.next()?);
        Some((mode, id, facts.next()?.parse().ok()?, path))
    })
}

fn joined<'a>(paths: impl IntoIterator<Item = &'a String>) -> Vec<u8> {
    let paths: Vec<&str> = paths.into_iter().map(String::as_str).collect();
    paths.join("\0").into_bytes()
}

impl Git {
    fn remembered(&self) -> BTreeMap<String, Versions> {
        let listed = self.read(&["ls-files", "--resolve-undo", "--full-name", "-z"]);
        let mut files: BTreeMap<String, Versions> = BTreeMap::new();
        for (mode, id, stage, path) in entries(&listed.unwrap_or_default()) {
            if let Some(place @ 0..3) = stage.checked_sub(1) {
                let versions = files.entry(path.to_owned()).or_default();
                versions[place] = Some((mode.to_owned(), id.to_owned()));
            }
        }
        files
    }

    /// The files resolved since git left them in conflict, by path. It still tells them after the
    /// commit of the merge, when they are of no use any more.
    pub fn resolved_conflicts(&self) -> Vec<Resolved> {
        let mut files = self.remembered();
        let conflicts = self.conflicts();
        files.retain(|path, _| !conflicts.contains(path));
        if files.is_empty() {
            return Vec::new();
        }
        let staged = self.read(&["ls-files", "--stage", "--full-name", "-z"]);
        let staged = staged.unwrap_or_default();
        let staged: BTreeMap<&str, &str> = entries(&staged)
            .filter(|(.., path)| files.contains_key(*path))
            .map(|(_, id, _, path)| (path, id))
            .collect();
        let files = files.iter().map(|(path, versions)| {
            let now = staged.get(path.as_str());
            let is = |stage: usize| {
                let version = versions[stage].as_ref();
                version.is_some_and(|(_, id)| Some(&id.as_str()) == now)
            };
            let outcome = match now {
                None => Outcome::Deleted,
                Some(_) if is(1) => Outcome::Kept(GitStage::Ours),
                Some(_) if is(2) => Outcome::Kept(GitStage::Theirs),
                Some(_) => Outcome::Own,
            };
            Resolved {
                path: path.clone(),
                outcome,
            }
        });
        files.collect()
    }

    pub(crate) fn resolve_whole(
        &self,
        action: &GitAction,
        keep: &[String],
        delete: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let run = |args: &[&str], paths: &[String]| {
            let mut command = self.command();
            command.args(args);
            self.launch(&mut command, Some(joined(paths)), cancelled)
        };
        let listed = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        if !keep.is_empty() {
            run(&action.args(), keep)?;
            let add = ["--literal-pathspecs", "add", listed[0], listed[1]];
            run(&add, keep)?;
        }
        if !delete.is_empty() {
            let remove = ["--literal-pathspecs", "rm", "--quiet", listed[0], listed[1]];
            run(&remove, delete)?;
        }
        Ok(())
    }

    /// Gives the index the versions it had, then the files the look the merge gave them.
    pub(crate) fn unresolve(
        &self,
        action: &GitAction,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let known = self.remembered();
        let mut index = String::new();
        let (mut both, mut ours, mut theirs) = (Vec::new(), Vec::new(), Vec::new());
        for path in paths {
            let Some(versions) = known.get(path) else {
                return Err(GitProblem::ConflictForgotten(path.clone()).into());
            };
            let mut present = versions.iter().flatten();
            let none = present.next().map_or(0, |(_, id)| id.len());
            // The resolved version leaves the index first.
            index.push_str(&format!("0 {}\t{path}\0", "0".repeat(none)));
            for (place, version) in versions.iter().enumerate() {
                if let Some((mode, id)) = version {
                    index.push_str(&format!("{mode} {id} {}\t{path}\0", place + 1));
                }
            }
            let is_submodule = versions.iter().flatten().any(|(mode, _)| mode == SUBMODULE);
            match versions {
                // Its folder holds its own repository.
                _ if is_submodule => {}
                [_, Some(_), Some(_)] => both.push(path.clone()),
                [_, Some(_), None] => ours.push(path.clone()),
                [_, None, Some(_)] => theirs.push(path.clone()),
                [_, None, None] => {}
            }
        }
        let mut command = self.command();
        self.launch(
            command.args(action.args()),
            Some(index.into_bytes()),
            cancelled,
        )?;
        for (side, paths) in [("--merge", both), ("--ours", ours), ("--theirs", theirs)] {
            if paths.is_empty() {
                continue;
            }
            let mut command = self.command();
            command.args(["--literal-pathspecs", "checkout", side]);
            command.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
            self.launch(&mut command, Some(joined(&paths)), cancelled)?;
        }
        Ok(())
    }
}
