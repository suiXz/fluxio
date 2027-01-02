//! The plan of an interactive rebase, as the user arranges it before git runs it.

use crate::commit::CommitId;

/// What happens to one commit; the git words are kept, as in the todo file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}

impl RebaseAction {
    pub const ALL: [RebaseAction; 6] = [
        RebaseAction::Pick,
        RebaseAction::Reword,
        RebaseAction::Edit,
        RebaseAction::Squash,
        RebaseAction::Fixup,
        RebaseAction::Drop,
    ];

    pub fn word(self) -> &'static str {
        match self {
            RebaseAction::Pick => "pick",
            RebaseAction::Reword => "reword",
            RebaseAction::Edit => "edit",
            RebaseAction::Squash => "squash",
            RebaseAction::Fixup => "fixup",
            RebaseAction::Drop => "drop",
        }
    }

    /// The key that picks it in the plan, as in git's editor.
    pub fn key(self) -> char {
        self.word().chars().next().unwrap_or('p')
    }

    pub fn from_key(key: char) -> Option<RebaseAction> {
        let key = key.to_ascii_lowercase();
        Self::ALL.into_iter().find(|action| action.key() == key)
    }

    /// Joins the commit to the one applied before it.
    pub fn joins(self) -> bool {
        matches!(self, RebaseAction::Squash | RebaseAction::Fixup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebaseStep {
    pub commit: CommitId,
    pub summary: String,
    /// The whole message of the commit as it is now.
    pub message: String,
    pub action: RebaseAction,
    /// On the first commit of a group: the message the user wrote for it.
    pub new_message: Option<String>,
}

impl RebaseStep {
    pub fn new(commit: CommitId, summary: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            commit,
            summary: summary.into(),
            message: message.into(),
            action: RebaseAction::Pick,
            new_message: None,
        }
    }
}

/// Why a plan cannot run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanProblem {
    /// A squash or fixup with no kept commit under it, by its row.
    SquashWithoutBase(usize),
    /// Every commit is dropped.
    Empty,
}

/// What the plan does, counted for its footer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanSummary {
    pub before: usize,
    pub after: usize,
    pub squashed: usize,
    pub dropped: usize,
    pub reworded: usize,
    pub stops: usize,
}

/// A commit that the plan leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The row it comes from.
    pub root: usize,
    /// The rows joined to it, oldest first.
    pub joined: Vec<usize>,
    /// The first line of its message.
    pub title: String,
    /// Whether a reword changes its message.
    pub is_reworded: bool,
}

/// The commits after `base`, newest first as in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebasePlan {
    pub base: CommitId,
    pub steps: Vec<RebaseStep>,
    original: Vec<CommitId>,
}

impl RebasePlan {
    pub fn new(base: CommitId, steps: Vec<RebaseStep>) -> Self {
        let original = steps.iter().map(|step| step.commit.clone()).collect();
        Self {
            base,
            steps,
            original,
        }
    }

    pub fn set_action(&mut self, index: usize, action: RebaseAction) {
        if let Some(step) = self.steps.get_mut(index) {
            step.action = action;
        }
    }

    /// Moves a row towards the newest end; nothing at the top.
    pub fn move_up(&mut self, index: usize) -> bool {
        index > 0 && self.move_to(index, index - 1)
    }

    pub fn move_down(&mut self, index: usize) -> bool {
        self.move_to(index, index + 1)
    }

    pub fn move_to(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.steps.len() || to >= self.steps.len() {
            return false;
        }
        let step = self.steps.remove(from);
        self.steps.insert(to, step);
        true
    }

    /// The upper row of two neighbours that changed places, when the plan does nothing else.
    pub fn swapped(&self) -> Option<usize> {
        let order = self.steps.iter().map(|step| &step.commit);
        let upper = order
            .zip(&self.original)
            .position(|(now, was)| now != was)?;
        let mut plan = self.clone();
        plan.move_down(upper);
        (!plan.is_changed()).then_some(upper)
    }

    /// Gives `action` to several commits. To join them, they first go down right above the oldest,
    /// which stays as it is; a drop leaves every commit in its place.
    pub fn gather(&mut self, commits: &[CommitId], action: RebaseAction) {
        let is_chosen = |step: &RebaseStep| commits.contains(&step.commit);
        let Some(oldest) = self.steps.iter().rposition(is_chosen) else {
            return;
        };
        if !action.joins() {
            for step in self.steps.iter_mut().filter(|step| is_chosen(step)) {
                step.action = action;
            }
            return;
        }
        let older = self.steps.split_off(oldest);
        let newer = std::mem::take(&mut self.steps);
        let (mut joined, others): (Vec<_>, Vec<_>) = newer.into_iter().partition(is_chosen);
        for step in &mut joined {
            step.action = action;
        }
        self.steps = others;
        self.steps.extend(joined);
        self.steps.extend(older);
    }

    /// How many older commits a row went under.
    pub fn moved_down(&self, index: usize) -> usize {
        let place = |id: &CommitId| self.original.iter().position(|other| other == id);
        let Some(before) = self.steps.get(index).and_then(|step| place(&step.commit)) else {
            return 0;
        };
        let above = self.steps[..index].iter();
        above
            .filter(|step| place(&step.commit) > Some(before))
            .count()
    }

    /// The kept commit a row is joined to, itself when it starts a group.
    pub fn group_root(&self, index: usize) -> Option<usize> {
        let step = self.steps.get(index)?;
        match step.action {
            RebaseAction::Drop => None,
            action if action.joins() => (index + 1..self.steps.len()).find(|&below| {
                let action = self.steps[below].action;
                action != RebaseAction::Drop && !action.joins()
            }),
            _ => Some(index),
        }
    }

    /// Rows joined to `root`, oldest first, without the root.
    fn members(&self, root: usize) -> Vec<usize> {
        (0..root)
            .rev()
            .filter(|&index| {
                self.steps[index].action.joins() && self.group_root(index) == Some(root)
            })
            .collect()
    }

    /// True when a squash takes part, so the group needs a message of its own.
    pub fn has_squash(&self, root: usize) -> bool {
        self.members(root)
            .iter()
            .any(|&index| self.steps[index].action == RebaseAction::Squash)
    }

    /// The message the group of a row will have: the one written, else git's own.
    pub fn group_message(&self, index: usize) -> String {
        let Some(root) = self.group_root(index) else {
            return String::new();
        };
        let step = &self.steps[root];
        if let Some(message) = &step.new_message {
            return message.clone();
        }
        let mut parts = vec![step.message.trim_end().to_string()];
        for member in self.members(root) {
            if self.steps[member].action == RebaseAction::Squash {
                parts.push(self.steps[member].message.trim_end().to_string());
            }
        }
        parts.join("\n\n")
    }

    pub fn set_message(&mut self, index: usize, message: String) {
        if let Some(root) = self.group_root(index) {
            self.steps[root].new_message = Some(message);
        }
    }

    /// A group whose message differs from what git would make, by its root.
    fn new_message(&self, root: usize) -> Option<String> {
        let step = &self.steps[root];
        let reworded = step.action == RebaseAction::Reword
            && step
                .new_message
                .as_ref()
                .is_some_and(|message| message.trim_end() != step.message.trim_end());
        (reworded || self.has_squash(root)).then(|| self.group_message(root))
    }

    pub fn is_changed(&self) -> bool {
        let order = self.steps.iter().map(|step| &step.commit);
        !order.eq(self.original.iter())
            || self.steps.iter().enumerate().any(|(index, step)| {
                !matches!(step.action, RebaseAction::Pick | RebaseAction::Reword)
                    || self.new_message(index).is_some()
            })
    }

    pub fn problems(&self) -> Vec<PlanProblem> {
        let mut problems: Vec<PlanProblem> = (0..self.steps.len())
            .filter(|&index| self.steps[index].action.joins() && self.group_root(index).is_none())
            .map(PlanProblem::SquashWithoutBase)
            .collect();
        if self
            .steps
            .iter()
            .all(|step| step.action == RebaseAction::Drop)
        {
            problems.push(PlanProblem::Empty);
        }
        problems
    }

    pub fn summary(&self) -> PlanSummary {
        let count = |action| {
            self.steps
                .iter()
                .filter(|step| step.action == action)
                .count()
        };
        let reworded = (0..self.steps.len())
            .filter(|&index| self.steps[index].action == RebaseAction::Reword)
            .filter(|&index| self.new_message(index).is_some())
            .count();
        let squashed = count(RebaseAction::Squash) + count(RebaseAction::Fixup);
        let dropped = count(RebaseAction::Drop);
        PlanSummary {
            before: self.steps.len(),
            after: self.steps.len() - squashed - dropped,
            squashed,
            dropped,
            reworded,
            stops: count(RebaseAction::Edit),
        }
    }

    /// What is left once the plan has run, newest first.
    pub fn outcome(&self) -> Vec<Outcome> {
        let mut left: Vec<Outcome> = Vec::new();
        for (index, step) in self.steps.iter().enumerate().rev() {
            match step.action {
                RebaseAction::Drop => {}
                action if action.joins() => {
                    if let Some(under) = left.last_mut() {
                        under.joined.push(index);
                    }
                }
                action => {
                    let written = step.new_message.as_deref();
                    let title = written.and_then(|text| text.trim_start().lines().next());
                    left.push(Outcome {
                        root: index,
                        joined: Vec::new(),
                        title: title.unwrap_or(&step.summary).to_owned(),
                        is_reworded: action == RebaseAction::Reword
                            && written
                                .is_some_and(|text| text.trim_end() != step.message.trim_end()),
                    });
                }
            }
        }
        left.reverse();
        left
    }

    /// The groups that get a message from Fluxio: their root row and the message.
    pub fn messages(&self) -> Vec<(usize, String)> {
        (0..self.steps.len())
            .rev()
            .filter(|&index| self.group_root(index) == Some(index))
            .filter_map(|root| Some((root, self.new_message(root)?)))
            .collect()
    }

    /// git's todo file, oldest first; `message_file` gives the quoted path of a group's message,
    /// and each branch of `branches` follows the commit it is on, once its group is done.
    pub fn todo(
        &self,
        message_file: &dyn Fn(usize) -> String,
        branches: &[(String, CommitId)],
    ) -> String {
        let mut lines = Vec::new();
        let mut open: Option<usize> = None;
        let mut waiting: Vec<&str> = Vec::new();
        let close = |open: Option<usize>, waiting: &mut Vec<&str>, lines: &mut Vec<String>| {
            if let Some(root) = open
                && self.new_message(root).is_some()
            {
                let file = message_file(root);
                lines.push(format!(
                    "exec git commit --amend --only --allow-empty -F {file}"
                ));
            }
            for branch in waiting.drain(..) {
                lines.push(format!("update-ref refs/heads/{branch}"));
            }
        };
        for (index, step) in self.steps.iter().enumerate().rev() {
            let word = match step.action {
                RebaseAction::Reword => "pick",
                action => action.word(),
            };
            if self.group_root(index) == Some(index) {
                close(open.take(), &mut waiting, &mut lines);
                open = Some(index);
            }
            lines.push(format!("{word} {}", step.commit));
            let here = branches.iter().filter(|(_, commit)| *commit == step.commit);
            waiting.extend(here.map(|(branch, _)| branch.as_str()));
        }
        close(open, &mut waiting, &mut lines);
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}
