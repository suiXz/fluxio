//! The branches of GitFlow, under the names a repository gives them.

/// A branch of GitFlow that is started, worked on, then finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlowKind {
    Feature,
    Release,
    Hotfix,
}

impl FlowKind {
    pub const ALL: [FlowKind; 3] = [FlowKind::Feature, FlowKind::Release, FlowKind::Hotfix];
}

/// How a repository names its branches and its tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFlow {
    /// The branch of what is released.
    pub main: String,
    /// The branch of what comes next.
    pub develop: String,
    /// What the names of the branches of each kind start with.
    pub feature: String,
    pub release: String,
    pub hotfix: String,
    /// What the names of the tags start with; often nothing.
    pub tag: String,
    /// Set by a tool that writes them its own way: only that tool changes them.
    pub is_foreign: bool,
}

impl Default for GitFlow {
    fn default() -> Self {
        Self {
            main: "main".into(),
            develop: "develop".into(),
            feature: "feature/".into(),
            release: "release/".into(),
            hotfix: "hotfix/".into(),
            tag: "v".into(),
            is_foreign: false,
        }
    }
}

impl GitFlow {
    pub fn prefix(&self, kind: FlowKind) -> &str {
        match kind {
            FlowKind::Feature => &self.feature,
            FlowKind::Release => &self.release,
            FlowKind::Hotfix => &self.hotfix,
        }
    }

    /// The branch that one of this kind starts from.
    pub fn start(&self, kind: FlowKind) -> &str {
        match kind {
            FlowKind::Feature | FlowKind::Release => &self.develop,
            FlowKind::Hotfix => &self.main,
        }
    }

    /// The kind of a branch and its name without prefix; nothing for one that is not of GitFlow.
    pub fn part_of<'a>(&self, branch: &'a str) -> Option<(FlowKind, &'a str)> {
        if branch == self.main || branch == self.develop {
            return None;
        }
        let parts = FlowKind::ALL.into_iter().filter_map(|kind| {
            let prefix = self.prefix(kind);
            // Without a prefix, every branch would be one of them.
            let name = branch.strip_prefix(prefix).filter(|_| !prefix.is_empty())?;
            (!name.is_empty()).then_some((kind, name))
        });
        // One prefix may start another: the longest says the most.
        parts.max_by_key(|(kind, _)| self.prefix(*kind).len())
    }
}

/// One of the things done to finish a branch, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowStep {
    /// The branch, or what the first merge made, joined to this branch.
    Merge(String),
    Tag,
    /// The finished branch deleted here.
    Delete,
    Push,
}

/// How far the end of a branch is, when it waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowProgress {
    pub kind: FlowKind,
    /// The name of the branch without its prefix.
    pub name: String,
    /// The step it is on, counted from 1, and how many there are.
    pub step: (usize, usize),
    pub at: FlowStep,
    /// The branch its commits are in already, on the way to the next one.
    pub joined: Option<String>,
}
