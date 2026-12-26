//! Finishes a branch of GitFlow: merges, a tag, a deletion and a push, done as a single thing.
//!
//! What is done so far is written in the folder of git after each step, so that a conflict can be
//! resolved after Fluxio was closed, and everything put back as it was.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, FlowKind, FlowProgress, FlowStep, OperationKind};
use serde_json::{Value, json};

use crate::actions::{Git, GitAction, GitFailure, GitProblem, MergeMode};
use crate::reset::Followed;

/// Ours: git knows nothing of it.
const STATE: &str = "FLUXIO_GITFLOW";

/// What finishing a branch has to do, as it was shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishFlow {
    pub kind: FlowKind,
    /// The name of the branch without its prefix.
    pub name: String,
    pub branch: String,
    pub at: CommitId,
    /// The branches that take it, in this order, and where they are: the first one takes the
    /// branch, the next one what this merge made.
    pub into: Vec<(String, CommitId)>,
    /// Name and message of the tag put on the first merge.
    pub tag: Option<(String, String)>,
    /// The message of a single commit, in place of a merge.
    pub squash: Option<String>,
    /// Leaves the branch here.
    pub keep: bool,
    /// The remote that gets the branches and the tag.
    pub push: Option<String>,
}

/// What finishing a branch did, for its undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedFlow {
    pub kind: FlowKind,
    pub name: String,
    /// The branch that was checked out.
    pub from: String,
    pub moved: Vec<MovedBranch>,
    pub tag: Option<(String, CommitId)>,
    pub deleted: Option<GoneBranch>,
    /// The remote that has it all.
    pub sent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedBranch {
    pub branch: String,
    pub before: CommitId,
    pub after: CommitId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoneBranch {
    pub branch: String,
    pub at: CommitId,
    pub upstream: Option<Followed>,
}

/// What a merge would do, known without touching anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Forecast {
    Clean,
    /// Files that would be in conflict.
    Conflicts(Vec<String>),
    /// This git cannot tell.
    Unknown,
}

impl FinishFlow {
    /// What there is to do, in this order.
    pub fn steps(&self) -> Vec<FlowStep> {
        let mut steps = Vec::new();
        for (index, (branch, _)) in self.into.iter().enumerate() {
            steps.push(FlowStep::Merge(branch.clone()));
            if index == 0 && self.tag.is_some() {
                steps.push(FlowStep::Tag);
            }
        }
        steps.extend((!self.keep).then_some(FlowStep::Delete));
        steps.extend(self.push.is_some().then_some(FlowStep::Push));
        steps
    }

    /// The message of the merge into a branch, as git and git-flow write it.
    fn message(&self, into: &str) -> String {
        let is_first = self.into.first().is_some_and(|(first, _)| first == into);
        let what = match &self.tag {
            Some((tag, _)) if !is_first => format!("tag '{tag}'"),
            _ => format!("branch '{}'", self.branch),
        };
        match self.into.len() > 1 && is_first {
            true => format!("Merge {what}"),
            false => format!("Merge {what} into {into}"),
        }
    }
}

/// How far the end of a branch is.
#[derive(Clone, Debug, PartialEq)]
struct State {
    finish: FinishFlow,
    done: FinishedFlow,
    /// Steps that are done.
    step: usize,
}

/// Whether the end of a branch waits for the user.
pub(crate) fn is_waiting(git_dir: &Path) -> bool {
    State::read(git_dir).is_some()
}

/// Where the end of a branch waits for the user.
pub(crate) fn progress(git_dir: &Path) -> Option<FlowProgress> {
    let State { finish, step, .. } = State::read(git_dir)?;
    let steps = finish.steps();
    let at = steps.get(step)?.clone();
    let joined = finish.into.first().filter(|(name, _)| {
        let first = FlowStep::Merge(name.clone());
        at != first
    });
    Some(FlowProgress {
        kind: finish.kind,
        name: finish.name.clone(),
        step: (step + 1, steps.len()),
        joined: joined.map(|(name, _)| name.clone()),
        at,
    })
}

impl State {
    fn read(git_dir: &Path) -> Option<State> {
        let text = std::fs::read(git_dir.join(STATE)).ok()?;
        State::from_json(&serde_json::from_slice(&text).ok()?)
    }

    /// Written whole or not at all.
    fn save(&self, git_dir: &Path) -> Result<(), GitFailure> {
        let (file, new) = (git_dir.join(STATE), git_dir.join(format!("{STATE}.new")));
        let written = std::fs::write(&new, self.to_json().to_string());
        written
            .and_then(|()| std::fs::rename(&new, &file))
            .map_err(|error| GitFailure {
                message: format!("{}: {error}", file.display()),
                ..Default::default()
            })
    }

    fn forget(git_dir: &Path) {
        let _ = std::fs::remove_file(git_dir.join(STATE));
    }

    fn to_json(&self) -> Value {
        let (finish, done) = (&self.finish, &self.done);
        let kind = match finish.kind {
            FlowKind::Feature => "feature",
            FlowKind::Release => "release",
            FlowKind::Hotfix => "hotfix",
        };
        let into = finish.into.iter().map(|(name, id)| [name, id.as_str()]);
        let moved = done.moved.iter().map(|moved| {
            let (before, after) = (moved.before.as_str(), moved.after.as_str());
            [moved.branch.as_str(), before, after]
        });
        let deleted = done.deleted.as_ref().map(|gone| {
            let upstream = gone.upstream.as_ref();
            let upstream = upstream.map(|followed| [&followed.remote, &followed.merge]);
            json!({ "branch": gone.branch, "at": gone.at.as_str(), "upstream": upstream })
        });
        json!({
            "kind": kind,
            "name": finish.name,
            "branch": finish.branch,
            "at": finish.at.as_str(),
            "into": into.collect::<Vec<_>>(),
            "tag": finish.tag.as_ref().map(|(name, message)| [name, message]),
            "squash": finish.squash,
            "keep": finish.keep,
            "push": finish.push,
            "step": self.step,
            "from": done.from,
            "moved": moved.collect::<Vec<_>>(),
            "tagged": done.tag.as_ref().map(|(name, id)| [name, id.as_str()]),
            "deleted": deleted,
        })
    }

    fn from_json(value: &Value) -> Option<State> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let id = |value: &Value| text(value).map(CommitId::new);
        let list = |key: &str| value[key].as_array();
        let finish = FinishFlow {
            kind: match value["kind"].as_str()? {
                "feature" => FlowKind::Feature,
                "release" => FlowKind::Release,
                "hotfix" => FlowKind::Hotfix,
                _ => return None,
            },
            name: text(&value["name"])?,
            branch: text(&value["branch"])?,
            at: id(&value["at"])?,
            into: list("into")?
                .iter()
                .map(|pair| Some((text(&pair[0])?, id(&pair[1])?)))
                .collect::<Option<_>>()?,
            tag: text(&value["tag"][0]).zip(text(&value["tag"][1])),
            squash: text(&value["squash"]),
            keep: value["keep"].as_bool()?,
            push: text(&value["push"]),
        };
        let gone = &value["deleted"];
        let upstream = text(&gone["upstream"][0]).zip(text(&gone["upstream"][1]));
        let done = FinishedFlow {
            kind: finish.kind,
            name: finish.name.clone(),
            sent: None,
            from: text(&value["from"])?,
            moved: list("moved")?
                .iter()
                .map(|moved| {
                    Some(MovedBranch {
                        branch: text(&moved[0])?,
                        before: id(&moved[1])?,
                        after: id(&moved[2])?,
                    })
                })
                .collect::<Option<_>>()?,
            tag: text(&value["tagged"][0]).zip(id(&value["tagged"][1])),
            deleted: text(&gone["branch"])
                .zip(id(&gone["at"]))
                .map(|(branch, at)| GoneBranch {
                    branch,
                    at,
                    upstream: upstream.map(|(remote, merge)| Followed { remote, merge }),
                }),
        };
        let step = usize::try_from(value["step"].as_u64()?).ok()?;
        // Whatever wrote it: a merge step needs its branch.
        (done.moved.len() == finish.into.len() && !finish.into.is_empty()).then_some(State {
            finish,
            done,
            step,
        })
    }
}

impl GitAction {
    /// Whether its success is the end of a branch of GitFlow.
    pub fn ends_flow(&self) -> bool {
        matches!(
            self,
            GitAction::FinishFlow(_)
                | GitAction::Continue(OperationKind::Flow)
                | GitAction::SkipCommit(OperationKind::Flow)
        )
    }
}

impl Git {
    /// Finishes a branch, goes on after a stop, or puts everything back. Gives what undoes it.
    pub(crate) fn finish_flow(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<Option<FinishedFlow>, GitFailure> {
        let git_dir = self.git_dir().ok_or_else(GitFailure::default)?;
        let waiting = || State::read(&git_dir).ok_or(GitProblem::HeadMoved);
        match action {
            // Done again when a server refuses a login: everything but the push is done by then.
            GitAction::FinishFlow(finish)
                if State::read(&git_dir).is_some_and(|state| state.finish == **finish) =>
            {
                let again = GitAction::Continue(OperationKind::Flow);
                self.finish_flow(&again, cancelled)
            }
            GitAction::FinishFlow(_) if is_waiting(&git_dir) => Err(GitProblem::HeadMoved.into()),
            GitAction::FinishFlow(finish) => {
                let mut state = self.start_flow(finish)?;
                state.save(&git_dir)?;
                let ended = self.take_steps(&mut state, &git_dir, cancelled);
                if ended.is_err() && !self.waits_in(&state, &git_dir) {
                    // All of it or nothing.
                    self.put_flow_back(state, &git_dir)?;
                }
                ended.map(Some)
            }
            GitAction::Continue(_) => {
                let mut state = waiting()?;
                match self.started_by_git(&git_dir) {
                    Some(OperationKind::Merge) => {
                        self.one_command(&GitAction::Continue(OperationKind::Merge), cancelled)?;
                    }
                    Some(OperationKind::Squash) => self.end_squash(cancelled)?,
                    _ => {}
                }
                self.take_steps(&mut state, &git_dir, cancelled).map(Some)
            }
            GitAction::SkipCommit(_) => {
                let mut state = waiting()?;
                state.finish.push = None;
                self.take_steps(&mut state, &git_dir, cancelled).map(Some)
            }
            GitAction::Abort(_) => self.put_flow_back(waiting()?, &git_dir).map(|()| None),
            GitAction::UndoFlow(finished) => self.undo_flow(finished, cancelled).map(|()| None),
            _ => Ok(None),
        }
    }

    /// Checks that everything is as it was shown, before anything moves.
    fn start_flow(&self, finish: &FinishFlow) -> Result<State, GitFailure> {
        if self.has_changes() {
            return Err(GitProblem::ChangesFirst.into());
        }
        let mut branches: Vec<&str> = finish.into.iter().map(|(name, _)| name.as_str()).collect();
        let seen = finish.into.iter().map(|(name, id)| (name, id));
        let mut seen = seen.chain([(&finish.branch, &finish.at)]);
        if seen.any(|(name, id)| self.tip(name).as_ref() != Some(id)) {
            return Err(GitProblem::HeadMoved.into());
        }
        if let Some((tag, _)) = &finish.tag
            && self.tag_object(tag).is_some()
        {
            return Err(GitProblem::TagExists.into());
        }
        branches.extend((!finish.keep).then_some(finish.branch.as_str()));
        self.check_not_elsewhere(&branches)?;
        let from = self.read(&["symbolic-ref", "--short", "HEAD"]);
        let moved = finish.into.iter().map(|(name, id)| MovedBranch {
            branch: name.clone(),
            before: id.clone(),
            after: id.clone(),
        });
        Ok(State {
            done: FinishedFlow {
                kind: finish.kind,
                name: finish.name.clone(),
                sent: None,
                // On no branch, the end of this one is a good place to come back to.
                from: from.unwrap_or_else(|| finish.branch.clone()),
                moved: moved.collect(),
                tag: None,
                deleted: None,
            },
            finish: finish.clone(),
            step: 0,
        })
    }

    /// Whether a failure leaves the user something to do: conflicts, a hook, or the push alone.
    fn waits_in(&self, state: &State, git_dir: &Path) -> bool {
        let pushes = state.finish.steps().get(state.step) == Some(&FlowStep::Push);
        let has_stopped = self.started_by_git(git_dir).is_some();
        pushes || has_stopped && (!self.conflicts().is_empty() || self.was_refused())
    }

    fn take_steps(
        &self,
        state: &mut State,
        git_dir: &Path,
        cancelled: &AtomicBool,
    ) -> Result<FinishedFlow, GitFailure> {
        while let Some(step) = state.finish.steps().get(state.step) {
            match step {
                FlowStep::Merge(into) => self.merge_step(state, into, cancelled)?,
                FlowStep::Tag => self.tag_step(state, cancelled)?,
                FlowStep::Delete => self.delete_step(state, git_dir, cancelled)?,
                FlowStep::Push => self.push_step(state, cancelled)?,
            }
            state.step += 1;
            state.save(git_dir)?;
        }
        State::forget(git_dir);
        Ok(state.done.clone())
    }

    fn merge_step(
        &self,
        state: &mut State,
        into: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let finish = &state.finish;
        let place = state.done.moved.iter().position(|m| m.branch == into);
        let place = place.ok_or(GitProblem::HeadMoved)?;
        let before = &state.done.moved[place].before;
        let tip = self.tip(into).ok_or(GitProblem::HeadMoved)?;
        // Done already when the user has ended it by hand, or just before this one.
        if tip != *before {
            if !self.leads(before.as_str(), tip.as_str()) {
                return Err(GitProblem::HeadMoved.into());
            }
            state.done.moved[place].after = tip;
            return Ok(());
        }
        self.check_out(into, cancelled)?;
        let commit = match place {
            0 => finish.at.clone(),
            _ => state.done.moved[0].after.clone(),
        };
        let message = finish.squash.clone();
        let mode = match message {
            Some(_) => MergeMode::Squash,
            None => MergeMode::NoFastForward,
        };
        let merge = GitAction::Merge {
            commit: commit.clone(),
            mode,
            message: message.unwrap_or_else(|| finish.message(into)),
        };
        match &merge {
            GitAction::Merge {
                mode: MergeMode::Squash,
                message,
                ..
            } => self.squash(&merge, &commit, message, cancelled)?,
            _ => self.one_command(&merge, cancelled)?,
        }
        state.done.moved[place].after = self.tip(into).ok_or(GitProblem::HeadMoved)?;
        Ok(())
    }

    fn tag_step(&self, state: &mut State, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let Some((name, message)) = &state.finish.tag else {
            return Ok(());
        };
        let at = state.done.moved[0].after.clone();
        match self.read(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{name}^{{}}"),
        ]) {
            Some(tagged) if tagged == at.as_str() => {}
            Some(_) => return Err(GitProblem::TagExists.into()),
            None => {
                let tag = GitAction::CreateTag {
                    name: name.clone(),
                    at,
                    message: Some(message.clone()),
                };
                self.one_command(&tag, cancelled)?;
            }
        }
        let object = self.tag_object(name).ok_or(GitProblem::TagMoved)?;
        state.done.tag = Some((name.clone(), object));
        Ok(())
    }

    fn delete_step(
        &self,
        state: &mut State,
        git_dir: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let (branch, at) = (state.finish.branch.clone(), state.finish.at.clone());
        let Some(tip) = self.tip(&branch) else {
            return Ok(());
        };
        if tip != at {
            return Err(GitProblem::HeadMoved.into());
        }
        let last = state.finish.into.last().map(|(name, _)| name.clone());
        // Someone may have gone back to it while a conflict waited.
        if let Some(last) = last.filter(|_| self.is_on(&branch)) {
            self.check_out(&last, cancelled)?;
        }
        state.done.deleted = Some(GoneBranch {
            upstream: self.followed_by(&branch),
            branch: branch.clone(),
            at: at.clone(),
        });
        // What it followed is gone with it.
        state.save(git_dir)?;
        self.one_command(&GitAction::Delete { branch, at }, cancelled)
    }

    /// Sends the branches and the tag at once: the remote takes all of it or nothing.
    fn push_step(&self, state: &mut State, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let Some(remote) = &state.finish.push.clone() else {
            return Ok(());
        };
        let branches: Vec<&str> = state.done.moved.iter().map(|m| m.branch.as_str()).collect();
        if self.env.without_hooks {
            for branch in &branches {
                self.send_like_hook(branch, remote, cancelled)?;
            }
        }
        let mut forgotten = branches
            .iter()
            .filter_map(|branch| self.large_files_forgotten(branch, remote));
        let forgotten = forgotten.next();
        let mut refs = Vec::new();
        let mut unfollowed = Vec::new();
        for branch in branches {
            let followed = self.followed_by(branch);
            let here = format!("refs/heads/{branch}");
            let there = match &followed {
                Some(followed) if followed.remote == *remote => followed.merge.clone(),
                _ => here.clone(),
            };
            if followed.is_none() {
                unfollowed.push(branch);
            }
            refs.push(format!("{here}:{there}"));
        }
        if let Some((tag, _)) = &state.done.tag {
            refs.push(format!("refs/tags/{tag}:refs/tags/{tag}"));
        }
        let mut command = self.command();
        command.args(["push", "--porcelain", "--atomic"]);
        command.args(self.env.without_hooks.then_some("--no-verify"));
        let sent = self.launch(command.arg(remote).args(refs), None, cancelled);
        sent.map_err(
            |failure| match crate::actions::is_rejected(&failure.message) {
                true => GitProblem::PushRejected.into(),
                false => failure,
            },
        )?;
        for branch in unfollowed {
            let followed = Followed {
                remote: remote.clone(),
                merge: format!("refs/heads/{branch}"),
            };
            let _ = self.follow_again(branch, Some(&followed), cancelled);
        }
        self.tell_not_sent(forgotten);
        state.done.sent = Some(remote.clone());
        Ok(())
    }

    /// Checks out a branch; a hook that only fails after it changes nothing.
    fn check_out(&self, branch: &str, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        if self.is_on(branch) {
            return Ok(());
        }
        let switch = GitAction::Switch {
            branch: branch.to_owned(),
        };
        match self.one_command(&switch, cancelled) {
            Err(failure) if !failure.done => Err(failure),
            _ => Ok(()),
        }
    }

    /// Stops the end of a branch and undoes what it did, whatever step it is on.
    fn put_flow_back(&self, mut state: State, git_dir: &Path) -> Result<(), GitFailure> {
        // Even when the user has just stopped it.
        let never = AtomicBool::new(false);
        match self.started_by_git(git_dir) {
            Some(OperationKind::Merge) => {
                self.one_command(&GitAction::Abort(OperationKind::Merge), &never)?;
            }
            Some(OperationKind::Squash) => self.abort_squash(&never)?,
            _ => {}
        }
        // A merge ended by hand is still part of it.
        if let Some(FlowStep::Merge(into)) = state.finish.steps().get(state.step)
            && let Some(moved) = state.done.moved.iter_mut().find(|m| m.branch == *into)
            && let Some(tip) = self.tip(into)
            && self.first_parent(&tip).as_ref() == Some(&moved.before)
        {
            moved.after = tip;
        }
        let undone = self.undo_flow(&state.done, &never);
        // Once something else has moved, there is nothing left to wait for.
        let moved = |failure: &GitFailure| failure.problem == Some(GitProblem::FlowMoved);
        if undone.as_ref().err().is_none_or(moved) {
            State::forget(git_dir);
        }
        undone
    }

    /// Puts the branches and the tag back, all of them or none.
    fn undo_flow(&self, done: &FinishedFlow, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let is_there = |moved: &MovedBranch| self.tip(&moved.branch).as_ref() == Some(&moved.after);
        let tag = done
            .tag
            .as_ref()
            .map(|(name, id)| (name, id, self.tag_object(name)));
        let is_tagged = tag
            .as_ref()
            .is_none_or(|(_, id, now)| now.as_ref() == Some(id));
        let gone = done
            .deleted
            .as_ref()
            .map(|gone| (gone, self.tip(&gone.branch)));
        let is_gone = gone
            .as_ref()
            .is_none_or(|(gone, now)| now.as_ref().is_none_or(|now| *now == gone.at));
        if !done.moved.iter().all(is_there) || !is_tagged || !is_gone {
            return Err(GitProblem::FlowMoved.into());
        }
        if let Some((gone, None)) = &gone {
            let restore = GitAction::RestoreBranch {
                branch: gone.branch.clone(),
                at: gone.at.clone(),
                upstream: None,
            };
            self.one_command(&restore, cancelled)?;
            self.follow_again(&gone.branch, gone.upstream.as_ref(), cancelled)?;
        }
        if self.tip(&done.from).is_some() {
            self.check_out(&done.from, cancelled)?;
        }
        let moved = done
            .moved
            .iter()
            .filter(|moved| moved.before != moved.after);
        for MovedBranch {
            branch,
            before,
            after,
        } in moved
        {
            let (before, after) = (before.as_str(), after.as_str());
            let name = format!("refs/heads/{branch}");
            let mut command = self.command();
            match self.is_on(branch) {
                // Never --hard: a file changed since is kept, or the reset is refused.
                true => command.args(["reset", "--keep", before]),
                false => command.args(["update-ref", &name, before, after]),
            };
            self.launch(&mut command, None, cancelled)?;
        }
        if let Some((name, object, Some(_))) = tag {
            let delete = GitAction::DeleteTag {
                name: name.clone(),
                object: object.clone(),
            };
            self.one_command(&delete, cancelled)?;
        }
        Ok(())
    }

    fn tip(&self, branch: &str) -> Option<CommitId> {
        self.id_of(&format!("refs/heads/{branch}"))
    }

    /// What a tag points at: its own object when it has a message.
    fn tag_object(&self, tag: &str) -> Option<CommitId> {
        self.id_of(&format!("refs/tags/{tag}"))
    }

    fn first_parent(&self, commit: &CommitId) -> Option<CommitId> {
        self.id_of(&format!("{commit}^1"))
    }

    fn id_of(&self, name: &str) -> Option<CommitId> {
        let id = self.read(&["rev-parse", "--verify", "--quiet", name])?;
        Some(CommitId::new(id))
    }

    /// Says what each merge would do, in their order, without touching a branch or a file.
    pub fn forecast_flow(&self, finish: &FinishFlow) -> Vec<Forecast> {
        let mut theirs = finish.at.to_string();
        let mut forecasts = Vec::new();
        for (_, ours) in &finish.into {
            let (forecast, tree) = self.forecast(ours, &theirs);
            // The next branch takes what this merge makes.
            let made = tree.and_then(|tree| self.unnamed_merge(&tree, ours, &theirs));
            forecasts.push(forecast);
            match made {
                Some(made) => theirs = made,
                // Told from the branch itself, close to what will be merged.
                None => theirs = finish.at.to_string(),
            }
        }
        forecasts
    }

    /// What a merge would do, and the tree it would make when nothing is in conflict.
    fn forecast(&self, ours: &CommitId, theirs: &str) -> (Forecast, Option<String>) {
        let args = [
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
        ];
        let output = self
            .command()
            .args(args)
            .args([ours.as_str(), theirs])
            .output();
        let Ok(output) = output else {
            return (Forecast::Unknown, None);
        };
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.split('\0').filter(|line| !line.is_empty());
        let tree = lines.next().map(|tree| tree.trim().to_owned());
        match output.status.code() {
            Some(0) => (Forecast::Clean, tree),
            Some(1) => (
                Forecast::Conflicts(lines.map(str::to_owned).collect()),
                None,
            ),
            _ => (Forecast::Unknown, None),
        }
    }

    /// A merge commit on no branch, which git forgets by itself.
    fn unnamed_merge(&self, tree: &str, ours: &CommitId, theirs: &str) -> Option<String> {
        self.read(&[
            "-c",
            "user.name=Fluxio",
            "-c",
            "user.email=fluxio@localhost",
            "commit-tree",
            tree,
            "-p",
            ours.as_str(),
            "-p",
            theirs,
            "-m",
            "forecast",
        ])
    }
}
