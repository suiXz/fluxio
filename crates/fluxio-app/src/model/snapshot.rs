use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use fluxio_core::{
    Commit, CommitId, GitFlow, GitRef, GraphBuilder, GraphRow, Head, Operation, ReadError, RefKind,
    Remote, RepositoryReader, SparseTree, Submodule, TagInfo, Worktree, last_branch, order_commits,
};

use super::branch_state::{BranchState, History, branch_states, own_rows};
use super::format::display_summary;
use super::geometry::Dotted;
use super::version_order::newest_first;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelKind {
    /// `remote` is set when a remote branch of the same name points to the same commit.
    Branch {
        local: bool,
        remote: Option<String>,
        head: bool,
    },
    Tag,
    /// HEAD itself, only while it is on no branch.
    Head,
}

/// A ref name shown next to a commit; remote branches lose their remote prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefLabel {
    pub text: String,
    pub kind: LabelKind,
}

/// Everything the window shows about a repository, computed off the UI thread.
#[derive(Clone)]
pub struct RepoSnapshot {
    pub head: Head,
    pub refs: Vec<GitRef>,
    pub commits: Vec<Commit>,
    pub rows: Vec<GraphRow>,
    pub labels: Vec<Vec<RefLabel>>,
    pub max_lanes: usize,
    /// The merge or rebase waiting for the user.
    pub operation: Option<Operation>,
    /// Every tag with what its object says, sorted by name.
    pub tags: Arc<Vec<TagInfo>>,
    /// Every worktree of the repository, the main one first.
    pub worktrees: Arc<Vec<Worktree>>,
    /// Every submodule the repository declares, by path.
    pub submodules: Arc<Vec<Submodule>>,
    /// The remotes of the settings, by name.
    pub remotes: Arc<Vec<Remote>>,
    /// The start of the history was never received.
    pub is_shallow: bool,
    /// The folders left out of the disk; nothing when all are there.
    pub sparse: Option<Arc<SparseTree>>,
    /// The settings of GitFlow, once the repository has some.
    pub flow: Option<Arc<GitFlow>>,
    /// The branch left by a HEAD that is on none now.
    last_branch: Option<String>,
    index: HashMap<CommitId, usize>,
    /// The same in the whole history, found the first time it is asked for while some is hidden.
    whole_index: OnceLock<HashMap<CommitId, usize>>,
    stash_rows: HashSet<usize>,
    /// Lanes carrying a stash link in each row, below the stash itself.
    stash_links: HashMap<usize, Vec<usize>>,
    /// Names of the refs hidden from the graph; `refs` still lists them.
    hidden: HashSet<String>,
    /// The whole ordered history, kept only while some refs are hidden.
    all: Option<Arc<Vec<Commit>>>,
    /// Local branches compared with the remote ones, by name.
    branches: Arc<HashMap<String, BranchState>>,
    /// The places in HEAD's history, found the first time they are asked for.
    in_head: OnceLock<Vec<bool>>,
    /// How many commits each ref alone keeps, by full name, counted the first time they are asked for.
    lone: OnceLock<HashMap<String, usize>>,
    /// Row of the uncommitted changes, above the first commit; `rows` does not count it.
    working: Option<GraphRow>,
    /// Full name of the branch that keeps the first column.
    pinned: Option<String>,
}

/// What the user asked of the graph: none of it changes the history.
#[derive(Clone, Default)]
struct Shown {
    hidden: HashSet<String>,
    /// The whole ordered history, when some of it is hidden.
    all: Option<Arc<Vec<Commit>>>,
    working: bool,
    pinned: Option<String>,
}

/// What the graph is to show: the refs hidden from it, as given by `RepoSnapshot::hidden_keys`, the
/// row of the uncommitted changes, and the branch of the first column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub hidden: BTreeSet<String>,
    pub working: bool,
    pub pinned: Option<String>,
}

/// What keeps a commit in the history.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeper {
    /// Only the ref at this place.
    Ref(usize),
    /// Several refs, or a HEAD on no branch.
    Several,
}

/// Adds a keeper to those of a commit.
fn keep<'a>(keepers: &mut HashMap<&'a CommitId, Keeper>, id: &'a CommitId, keeper: Keeper) {
    let kept = keepers.entry(id).or_insert(keeper);
    if *kept != keeper {
        *kept = Keeper::Several;
    }
}

/// The commits of a branch on its own line of the graph, down to where it meets another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchLine {
    pub lane: usize,
    /// Its commits, from the tip.
    pub rows: BTreeSet<usize>,
    /// The row where it ends: the commit of the other line it meets, or its own last one.
    pub end: usize,
}

impl RepoSnapshot {
    pub fn load(reader: &dyn RepositoryReader) -> Result<Self, ReadError> {
        Self::load_shaped(reader, &Shape::default(), None)
    }

    /// Reads the repository, laid out once, as asked; the commits of `old` are not read again.
    pub fn load_shaped(
        reader: &dyn RepositoryReader,
        shape: &Shape,
        old: Option<&Self>,
    ) -> Result<Self, ReadError> {
        let head = reader.head()?;
        let refs = reader.refs()?;
        let commits = order_commits(match old {
            Some(old) => reader.commits_knowing(old.whole_commits())?,
            None => reader.commits()?,
        });
        // Settings that cannot be read only hide how far the remotes are.
        let tracking = reader.tracking().unwrap_or_default();
        let branches = Arc::new(branch_states(tracking, &refs, &head, &commits));
        let hidden = names_of(&refs, &shape.hidden);
        let (commits, all) = match hidden.is_empty() {
            true => (commits, None),
            false => {
                let shown = reachable(&commits, &refs, &hidden, &head);
                (shown, Some(Arc::new(commits)))
            }
        };
        let shown = Shown {
            hidden,
            all,
            working: shape.working,
            pinned: known_pin(&refs, shape.pinned.as_deref()),
        };
        let mut snapshot = Self::build(head, refs, commits, branches, shown);
        snapshot.is_shallow = reader.is_shallow();
        snapshot.sparse = reader.sparse_tree().unwrap_or_default().map(Arc::new);
        snapshot.operation = reader.operation().unwrap_or_default();
        // A tag that cannot be read still shows as a ref, only without its message.
        snapshot.tags = Arc::new(reader.tags().unwrap_or_default());
        // Worktrees that cannot be read only leave their section out.
        snapshot.worktrees = Arc::new(reader.worktrees().unwrap_or_default());
        // Submodules that cannot be read only leave their section out.
        snapshot.submodules = Arc::new(reader.submodules().unwrap_or_default());
        // Remotes that cannot be read only show through their branches.
        snapshot.remotes = Arc::new(reader.remotes().unwrap_or_default());
        snapshot.flow = reader.git_flow().map(Arc::new);
        snapshot.last_branch = snapshot.branch_left(reader);
        Ok(snapshot)
    }

    /// The branch to go back to while HEAD is on none.
    pub fn last_branch(&self) -> Option<&str> {
        self.last_branch.as_deref()
    }

    /// The branch HEAD was on before it left every branch, if it still exists.
    fn branch_left(&self, reader: &dyn RepositoryReader) -> Option<String> {
        if !matches!(self.head, Head::Detached { .. }) {
            return None;
        }
        // A reflog that cannot be read only leaves out the way back.
        let entries = reader.reflog("HEAD").unwrap_or_default()?;
        let name = last_branch(&entries)?;
        let mut refs = self.refs.iter();
        refs.any(|r| r.kind == RefKind::LocalBranch && r.name == name)
            .then(|| name.to_owned())
    }

    /// Whether the graph shows what is asked; refs that no longer exist do not count.
    pub fn has_shape(&self, shape: &Shape) -> bool {
        self.has_working() == shape.working
            && self.pinned == known_pin(&self.refs, shape.pinned.as_deref())
            && self.hidden == names_of(&self.refs, &shape.hidden)
    }

    /// The same history, shown as asked. A long one takes time: off the UI thread.
    pub fn shaped(&self, shape: &Shape) -> Self {
        self.shown_as(Shown {
            hidden: names_of(&self.refs, &shape.hidden),
            all: None,
            working: shape.working,
            pinned: known_pin(&self.refs, shape.pinned.as_deref()),
        })
    }

    /// The same history without the commits that only hidden refs reach.
    pub fn filtered(&self, hidden: &HashSet<String>) -> Self {
        let refs = self.refs.iter().filter(|r| hidden.contains(&r.name));
        self.shown_as(Shown {
            hidden: refs.map(|r| r.name.clone()).collect(),
            ..self.shown()
        })
    }

    /// Finds the commits shown, and the whole history when it is not them.
    fn shown_as(&self, shown: Shown) -> Self {
        let (commits, all) = match shown.hidden.is_empty() {
            _ if shown.hidden == self.hidden => (self.commits.clone(), self.all.clone()),
            true => (self.all_commits().to_vec(), None),
            false => {
                let whole = || Arc::new(self.commits.clone());
                let all = self.all.clone().unwrap_or_else(whole);
                let commits = reachable(&all, &self.refs, &shown.hidden, &self.head);
                (commits, Some(all))
            }
        };
        self.rebuilt(commits, Shown { all, ..shown })
    }

    /// The same repository with other commits shown, or shown in another way.
    fn rebuilt(&self, commits: Vec<Commit>, shown: Shown) -> Self {
        let mut snapshot = Self::build(
            self.head.clone(),
            self.refs.clone(),
            commits,
            self.branches.clone(),
            shown,
        );
        snapshot.is_shallow = self.is_shallow;
        snapshot.sparse = self.sparse.clone();
        snapshot.operation = self.operation.clone();
        snapshot.tags = self.tags.clone();
        snapshot.worktrees = self.worktrees.clone();
        snapshot.submodules = self.submodules.clone();
        snapshot.remotes = self.remotes.clone();
        snapshot.flow = self.flow.clone();
        snapshot.last_branch = self.last_branch.clone();
        snapshot
    }

    fn shown(&self) -> Shown {
        Shown {
            hidden: self.hidden.clone(),
            all: self.all.clone(),
            working: self.has_working(),
            pinned: self.pinned.clone(),
        }
    }

    /// Full name of the branch that keeps the first column.
    pub fn pinned(&self) -> Option<&str> {
        self.pinned.as_deref()
    }

    /// The line of the branch whose last commit is `tip`; none when the graph does not show it.
    pub fn branch_line(&self, tip: &CommitId) -> Option<BranchLine> {
        let mut row = self.row_of(tip)?;
        let lane = self.rows[row].lane;
        let mut rows = BTreeSet::from([row]);
        loop {
            let parent = self.commits[row].parents.first();
            let Some(next) = parent.and_then(|id| self.row_of(id)) else {
                return Some(BranchLine {
                    lane,
                    rows,
                    end: row,
                });
            };
            if self.rows[next].lane != lane {
                return Some(BranchLine {
                    lane,
                    rows,
                    end: next,
                });
            }
            row = next;
            rows.insert(row);
        }
    }

    /// The same history with or without the row of the uncommitted changes.
    pub fn with_working(&self, working: bool) -> Self {
        self.shown_as(Shown {
            working,
            ..self.shown()
        })
    }

    /// Place of a commit in the whole history, hidden or not.
    fn place(&self, id: &CommitId) -> Option<usize> {
        let index = match &self.all {
            Some(all) => self.whole_index.get_or_init(|| index_of(all)),
            None => &self.index,
        };
        index.get(id).copied()
    }

    /// Whether a remote branch has this commit.
    pub fn is_pushed(&self, id: &CommitId) -> bool {
        let Some(wanted) = self.place(id) else {
            return false;
        };
        let commits = self.all_commits();
        // Children come first: nothing under the commit leads to it.
        let above = |id: &CommitId| self.place(id).filter(|place| *place <= wanted);
        let remotes = self.refs.iter();
        let remotes = remotes.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
        let mut stack: Vec<usize> = remotes.filter_map(|r| above(&r.target)).collect();
        let mut seen = vec![false; wanted + 1];
        while let Some(place) = stack.pop() {
            if place == wanted {
                return true;
            }
            if !std::mem::replace(&mut seen[place], true) {
                stack.extend(commits[place].parents.iter().filter_map(above));
            }
        }
        false
    }

    pub fn has_working(&self) -> bool {
        self.working.is_some()
    }

    pub fn working_row(&self) -> Option<&GraphRow> {
        self.working.as_ref()
    }

    pub fn working_dotted(&self) -> Dotted {
        Dotted {
            outgoing: true,
            lanes: Vec::new(),
        }
    }

    pub fn hidden_count(&self) -> usize {
        self.hidden.len()
    }

    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.contains(name)
    }

    pub fn hidden_names(&self) -> &HashSet<String> {
        &self.hidden
    }

    /// What identifies the hidden refs from one reading of the repository to the next.
    pub fn hidden_keys(&self) -> BTreeSet<String> {
        self.keys_of(&self.hidden)
    }

    /// What identifies the refs of these names.
    pub fn keys_of(&self, names: &HashSet<String>) -> BTreeSet<String> {
        let refs = self.refs.iter().filter(|r| names.contains(&r.name));
        refs.map(filter_key).collect()
    }

    /// The names of the refs that these keys identify.
    pub fn names_of(&self, keys: &BTreeSet<String>) -> HashSet<String> {
        names_of(&self.refs, keys)
    }

    /// Every ref name but `kept`: hiding them shows only `kept`.
    pub fn all_ref_names_except(&self, kept: &str) -> HashSet<String> {
        self.refs
            .iter()
            .filter(|r| r.name != kept)
            .map(|r| r.name.clone())
            .collect()
    }

    fn build(
        head: Head,
        refs: Vec<GitRef>,
        commits: Vec<Commit>,
        branches: Arc<HashMap<String, BranchState>>,
        shown: Shown,
    ) -> Self {
        let Shown {
            hidden,
            all,
            working,
            pinned,
        } = shown;
        let visible: Vec<GitRef> = refs
            .iter()
            .filter(|r| !hidden.contains(&r.name))
            .cloned()
            .collect();
        let tip = refs
            .iter()
            .find(|r| Some(&r.full_name) == pinned.as_ref())
            .map(|r| &r.target)
            .filter(|tip| commits.iter().any(|c| c.id == **tip));
        let mut graph = match tip {
            Some(tip) => GraphBuilder::pinned(tip, head.target()),
            None => GraphBuilder::new(head.target()),
        };
        // Laid out first, on HEAD's commit: it takes the lane kept for HEAD.
        let working = working.then(|| {
            let parent = head
                .target()
                .filter(|id| commits.iter().any(|c| c.id == **id));
            graph.push(
                &CommitId::new(""),
                parent.map(std::slice::from_ref).unwrap_or_default(),
            )
        });
        let rows: Vec<GraphRow> = commits
            .iter()
            .map(|c| graph.push(&c.id, &c.parents))
            .collect();
        let index = index_of(&commits);
        let stash_rows: HashSet<usize> = visible
            .iter()
            .filter(|r| r.kind == RefKind::Stash)
            .filter_map(|r| index.get(&r.target).copied())
            .collect();
        let stash_links = stash_links(&stash_rows, &commits, &rows, &index);
        let labels = labels_by_row(&visible, &head, &index, commits.len());
        let widths = rows.iter().chain(&working).map(GraphRow::width);
        let max_lanes = widths.max().unwrap_or(0);
        Self {
            head,
            refs,
            commits,
            rows,
            labels,
            max_lanes,
            operation: None,
            tags: Arc::default(),
            worktrees: Arc::default(),
            submodules: Arc::default(),
            remotes: Arc::default(),
            is_shallow: false,
            sparse: None,
            flow: None,
            last_branch: None,
            index,
            whole_index: OnceLock::new(),
            stash_rows,
            stash_links,
            branches,
            hidden,
            all,
            in_head: OnceLock::new(),
            lone: OnceLock::new(),
            working,
            pinned,
        }
    }

    /// How a local branch compares with the remotes.
    pub fn branch_state(&self, name: &str) -> Option<&BranchState> {
        self.branches.get(name)
    }

    /// The current branch, unless HEAD is detached or has no commit.
    pub fn head_state(&self) -> Option<&BranchState> {
        match &self.head {
            Head::Branch { name, .. } => self.branch_state(name),
            _ => None,
        }
    }

    /// Commits that `from`, a ref given by its full name, or HEAD without it, has and that HEAD
    /// did not have in `old`.
    pub fn added_since(&self, old: &RepoSnapshot, from: Option<&str>) -> usize {
        let commits = self.all.as_deref().unwrap_or(&self.commits);
        let here: HashSet<&CommitId> = commits.iter().map(|c| &c.id).collect();
        // A rebase leaves the old commits behind: their nearest ancestors still here stand for them.
        let before = old.all.as_deref().unwrap_or(&old.commits);
        let parents: HashMap<&CommitId, &[CommitId]> = before
            .iter()
            .map(|c| (&c.id, c.parents.as_slice()))
            .collect();
        let mut stack: Vec<&CommitId> = old.head.target().into_iter().collect();
        let (mut kept, mut seen) = (Vec::new(), HashSet::new());
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            match here.contains(id) {
                true => kept.push(id),
                false => stack.extend(parents.get(id).copied().unwrap_or_default()),
            }
        }
        let from = from.and_then(|name| self.refs.iter().find(|r| r.full_name == name));
        let from = from.map(|r| &r.target).or(self.head.target());
        from.map_or(0, |from| History::new(commits).divergence(from, &kept).0)
    }

    /// Commits that only these branches keep, by full name, newest first: a stash does not count.
    pub fn only_on(&self, branches: &[&str]) -> Vec<&Commit> {
        let is_it = |r: &&GitRef| branches.contains(&r.full_name.as_str());
        let tips: Vec<&CommitId> = self.refs.iter().filter(is_it).map(|r| &r.target).collect();
        let others = self.refs.iter().filter(|r| !is_it(r));
        let others = others.filter(|r| r.kind != RefKind::Stash);
        let mut kept: Vec<&CommitId> = others.map(|r| &r.target).collect();
        if let Head::Detached { target } = &self.head {
            kept.push(target);
        }
        self.only_reached(&tips, &kept)
    }

    /// How many commits only this ref keeps, by full name: as `only_on`, but counted for all at once.
    pub fn count_only_on(&self, full_name: &str) -> usize {
        let lone = self.lone.get_or_init(|| self.lone_commits());
        lone.get(full_name).copied().unwrap_or_default()
    }

    /// Goes once through the history, where children come first, and hands the keeper of each
    /// commit to its parents.
    fn lone_commits(&self) -> HashMap<String, usize> {
        let mut keepers: HashMap<&CommitId, Keeper> = HashMap::new();
        if let Head::Detached { target } = &self.head {
            keep(&mut keepers, target, Keeper::Several);
        }
        let refs = self.refs.iter().enumerate();
        for (i, git_ref) in refs.filter(|(_, r)| r.kind != RefKind::Stash) {
            keep(&mut keepers, &git_ref.target, Keeper::Ref(i));
        }
        let mut counts = HashMap::new();
        for commit in self.all_commits() {
            let Some(keeper) = keepers.get(&commit.id).copied() else {
                continue;
            };
            for parent in &commit.parents {
                keep(&mut keepers, parent, keeper);
            }
            if let Keeper::Ref(i) = keeper {
                *counts.entry(self.refs[i].full_name.clone()).or_default() += 1;
            }
        }
        counts
    }

    /// Commits that only a HEAD on no branch keeps, newest first: a stash does not count.
    pub fn on_no_branch(&self) -> Vec<&Commit> {
        let Head::Detached { target } = &self.head else {
            return Vec::new();
        };
        let refs = self.refs.iter().filter(|r| r.kind != RefKind::Stash);
        let kept: Vec<&CommitId> = refs.map(|r| &r.target).collect();
        self.only_reached(&[target], &kept)
    }

    /// Commits `theirs` has and `ours` does not, newest first.
    pub fn only_in(&self, theirs: &CommitId, ours: &CommitId) -> Vec<&Commit> {
        self.only_reached(&[theirs], &[ours])
    }

    fn only_reached(&self, theirs: &[&CommitId], ours: &[&CommitId]) -> Vec<&Commit> {
        let commits = self.all_commits();
        let rows = own_rows(commits, |id| self.place(id), theirs, ours).into_iter();
        rows.map(|row| &commits[row]).collect()
    }

    /// The commits `id` comes from, with itself; the ones of hidden refs too.
    pub fn history_of(&self, id: &CommitId) -> HashSet<&CommitId> {
        let places = self.places_from(Some(id)).into_iter();
        let commits = self.all_commits().iter().zip(places);
        commits
            .filter(|(_, is_in)| *is_in)
            .map(|(c, _)| &c.id)
            .collect()
    }

    /// For each place of the whole history, whether the commit there is `id` or an ancestor of it.
    fn places_from(&self, id: Option<&CommitId>) -> Vec<bool> {
        let commits = self.all_commits();
        let mut seen = vec![false; commits.len()];
        let mut stack: Vec<usize> = id.and_then(|id| self.place(id)).into_iter().collect();
        while let Some(place) = stack.pop() {
            if !std::mem::replace(&mut seen[place], true) {
                let parents = commits[place].parents.iter();
                stack.extend(parents.filter_map(|p| self.place(p)));
            }
        }
        seen
    }

    /// The other worktree that has this branch checked out, if any: `here` is the one on screen.
    pub fn worktree_using(&self, branch: &str, here: &std::path::Path) -> Option<&Worktree> {
        // The path of this folder may be written in another way: its branch is here anyway.
        if matches!(&self.head, Head::Branch { name, .. } if name == branch) {
            return None;
        }
        let mut others = self.worktrees.iter().filter(|w| w.path != here);
        others.find(|worktree| worktree.branch() == Some(branch))
    }

    /// The tag of that name, with what its object says.
    pub fn tag(&self, name: &str) -> Option<&TagInfo> {
        self.tags.iter().find(|tag| tag.name == name)
    }

    /// Tags on a commit, newest version first.
    pub fn tags_on(&self, id: &CommitId) -> Vec<&TagInfo> {
        let mut tags: Vec<&TagInfo> = self
            .tags
            .iter()
            .filter(|tag| tag.commit.as_ref() == Some(id))
            .collect();
        tags.sort_by(|a, b| newest_first(&a.name, &b.name));
        tags
    }

    /// The commits read with all their parents: every one but the stashes.
    fn whole_commits(&self) -> Vec<Commit> {
        let stashes = self.refs.iter().filter(|r| r.kind == RefKind::Stash);
        let stashes: HashSet<&CommitId> = stashes.map(|r| &r.target).collect();
        let commits = self.all_commits().iter();
        let whole = commits.filter(|commit| !stashes.contains(&commit.id));
        whole.cloned().collect()
    }

    /// Every commit read, the hidden branches' included.
    pub fn all_commits(&self) -> &[Commit] {
        self.all
            .as_deref()
            .map_or(&self.commits, |all| all.as_slice())
    }

    /// Whether HEAD has the commit in its history.
    pub fn is_in_head(&self, id: &CommitId) -> bool {
        let read = || self.places_from(self.head.target());
        let is_there = |place: usize| self.in_head.get_or_init(read)[place];
        self.place(id).is_some_and(is_there)
    }

    /// Whether a ref reaches the commit, hidden from the graph or not.
    pub fn knows(&self, id: &CommitId) -> bool {
        self.place(id).is_some()
    }

    /// The names given to the stashes; those without any are left out.
    pub fn stash_names(&self) -> HashMap<CommitId, String> {
        let all = self.all.as_deref().unwrap_or(&self.commits);
        let stashes = self.refs.iter().filter(|r| r.kind == RefKind::Stash);
        let stashes: HashSet<&CommitId> = stashes.map(|r| &r.target).collect();
        let stashes = all.iter().filter(|commit| stashes.contains(&commit.id));
        let named = stashes.filter(|commit| !commit.summary.starts_with("WIP on "));
        named
            .map(|c| (c.id.clone(), display_summary(&c.summary, true).to_owned()))
            .collect()
    }

    pub fn row_of(&self, id: &CommitId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn head_row(&self) -> Option<usize> {
        self.head.target().and_then(|id| self.row_of(id))
    }

    pub fn is_stash(&self, row: usize) -> bool {
        self.stash_rows.contains(&row)
    }

    pub fn dotted(&self, row: usize) -> Dotted {
        let mut lanes = self.stash_links.get(&row).cloned().unwrap_or_default();
        let above_head = self.head_row().is_some_and(|head| row <= head);
        lanes.extend(self.working.iter().filter(|_| above_head).map(|w| w.lane));
        Dotted {
            outgoing: self.is_stash(row),
            lanes,
        }
    }
}

/// Place of each commit.
fn index_of(commits: &[Commit]) -> HashMap<CommitId, usize> {
    let places = commits.iter().enumerate();
    places.map(|(place, c)| (c.id.clone(), place)).collect()
}

/// A ref's name, or the commit of a stash: git renumbers stashes.
fn filter_key(git_ref: &GitRef) -> String {
    match git_ref.kind {
        RefKind::Stash => git_ref.target.to_string(),
        _ => git_ref.name.clone(),
    }
}

/// The names of the refs that these keys identify; the ones that no longer exist are ignored.
fn names_of(refs: &[GitRef], keys: &BTreeSet<String>) -> HashSet<String> {
    let known = refs.iter().filter(|r| keys.contains(&filter_key(r)));
    known.map(|r| r.name.clone()).collect()
}

/// The full name of the branch to pin, if it is there.
fn known_pin(refs: &[GitRef], pinned: Option<&str>) -> Option<String> {
    let known = pinned.filter(|name| refs.iter().any(|r| r.full_name == *name));
    known.map(str::to_owned)
}

/// A stash's lane, from the row under it down to its base commit (or the bottom if it is missing).
/// Commits reachable from the visible refs (and a detached HEAD), in their original order.
fn reachable(
    all: &[Commit],
    refs: &[GitRef],
    hidden: &HashSet<String>,
    head: &Head,
) -> Vec<Commit> {
    let index: HashMap<&CommitId, usize> =
        all.iter().enumerate().map(|(i, c)| (&c.id, i)).collect();
    let detached = match head {
        Head::Detached { target } => Some(target),
        _ => None,
    };
    let mut stack: Vec<usize> = refs
        .iter()
        .filter(|r| !hidden.contains(&r.name))
        .map(|r| &r.target)
        .chain(detached)
        .filter_map(|id| index.get(id).copied())
        .collect();
    let mut keep = vec![false; all.len()];
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut keep[i], true) {
            continue;
        }
        stack.extend(all[i].parents.iter().filter_map(|p| index.get(p).copied()));
    }
    all.iter()
        .zip(keep)
        .filter(|(_, kept)| *kept)
        .map(|(commit, _)| commit.clone())
        .collect()
}

fn stash_links(
    stash_rows: &HashSet<usize>,
    commits: &[Commit],
    rows: &[GraphRow],
    index: &HashMap<CommitId, usize>,
) -> HashMap<usize, Vec<usize>> {
    let mut links: HashMap<usize, Vec<usize>> = HashMap::new();
    for &stash in stash_rows {
        let base = commits[stash]
            .parents
            .first()
            .and_then(|parent| index.get(parent).copied())
            .unwrap_or(rows.len() - 1);
        for row in stash + 1..=base {
            links.entry(row).or_default().push(rows[stash].lane);
        }
    }
    for lanes in links.values_mut() {
        lanes.sort_unstable();
    }
    links
}

/// Head branch first, then other branches by name, then tags by name; stashes get none.
fn labels_by_row(
    refs: &[GitRef],
    head: &Head,
    index: &HashMap<CommitId, usize>,
    len: usize,
) -> Vec<Vec<RefLabel>> {
    let head_branch = match head {
        Head::Branch { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut branches: Vec<Vec<RefLabel>> = vec![Vec::new(); len];
    let mut tags: Vec<Vec<RefLabel>> = vec![Vec::new(); len];

    for git_ref in refs.iter().filter(|r| r.kind == RefKind::LocalBranch) {
        if let Some(&row) = index.get(&git_ref.target) {
            branches[row].push(RefLabel {
                text: git_ref.name.clone(),
                kind: LabelKind::Branch {
                    local: true,
                    remote: None,
                    head: head_branch == Some(git_ref.name.as_str()),
                },
            });
        }
    }
    for git_ref in refs {
        let RefKind::RemoteBranch { remote } = &git_ref.kind else {
            continue;
        };
        let Some(&row) = index.get(&git_ref.target) else {
            continue;
        };
        let text = git_ref
            .name
            .strip_prefix(&format!("{remote}/"))
            .unwrap_or(&git_ref.name)
            .to_owned();
        let same_local = branches[row].iter_mut().find(|l| {
            l.text == text
                && matches!(
                    l.kind,
                    LabelKind::Branch {
                        local: true,
                        remote: None,
                        ..
                    }
                )
        });
        match same_local {
            Some(label) => {
                if let LabelKind::Branch { remote: r, .. } = &mut label.kind {
                    *r = Some(remote.clone());
                }
            }
            None => branches[row].push(RefLabel {
                text,
                kind: LabelKind::Branch {
                    local: false,
                    remote: Some(remote.clone()),
                    head: false,
                },
            }),
        }
    }
    for git_ref in refs.iter().filter(|r| r.kind == RefKind::Tag) {
        if let Some(&row) = index.get(&git_ref.target) {
            tags[row].push(RefLabel {
                text: git_ref.name.clone(),
                kind: LabelKind::Tag,
            });
        }
    }

    let detached = match head {
        Head::Detached { target } => index.get(target).copied(),
        _ => None,
    };

    branches
        .into_iter()
        .zip(tags)
        .enumerate()
        .map(|(row, (mut branches, mut tags))| {
            branches.sort_by(|a, b| {
                let is_head = |l: &RefLabel| matches!(l.kind, LabelKind::Branch { head: true, .. });
                is_head(b)
                    .cmp(&is_head(a))
                    .then_with(|| a.text.cmp(&b.text))
            });
            tags.sort_by(|a, b| newest_first(&a.text, &b.text));
            let head = (detached == Some(row)).then(|| RefLabel {
                text: "HEAD".to_owned(),
                kind: LabelKind::Head,
            });
            head.into_iter().chain(branches).chain(tags).collect()
        })
        .collect()
}
