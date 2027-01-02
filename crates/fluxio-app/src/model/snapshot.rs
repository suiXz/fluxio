use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use fluxio_core::{
    CommitId, GitFlow, GitRef, Graph, GraphRow, Head, History, Operation, ReadError, RefKind,
    Remote, RepositoryReader, SparseTree, Submodule, TagInfo, Tips, Tracking, Worktree,
    last_branch,
};

use super::branch_state::{BranchState, branch_states, divergence, own_rows};
use super::commits::{Commits, Marked, Picked};
use super::focus::{Focus, Focused, Known, reduce};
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

/// Commits whose texts are read with the history.
const FIRST_TEXTS: usize = 200;

/// Everything the window shows about a repository, computed off the UI thread.
#[derive(Clone)]
pub struct RepoSnapshot {
    pub head: Head,
    pub refs: Vec<GitRef>,
    pub commits: Arc<Commits>,
    pub graph: Graph,
    /// The names of each row that has some.
    labels: HashMap<usize, Vec<RefLabel>>,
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
    stash_rows: HashSet<usize>,
    /// Lanes carrying a stash link in each row, below the stash itself.
    stash_links: HashMap<usize, Vec<usize>>,
    /// Names of the refs hidden from the graph; `refs` still lists them.
    hidden: HashSet<String>,
    /// The graph was asked for the current branch and its base only.
    focus: Option<Focus>,
    /// What came of it; none without any commit.
    focused: Option<Arc<Focused>>,
    /// The whole ordered history, kept only while some of it is left out.
    all: Option<Arc<Commits>>,
    /// Local branches compared with the remote ones, by name.
    branches: Arc<HashMap<String, BranchState>>,
    /// The places in HEAD's history, found the first time they are asked for.
    in_head: OnceLock<Vec<bool>>,
    /// How many commits each ref alone keeps, by full name, counted the first time they are asked for.
    lone: OnceLock<HashMap<String, usize>>,
    /// Full name of the branch that keeps the first column.
    pinned: Option<String>,
}

/// What the user asked of the graph: none of it changes the history.
#[derive(Clone, Default)]
struct Shown {
    hidden: HashSet<String>,
    focus: Option<Focus>,
    focused: Option<Arc<Focused>>,
    /// The whole ordered history, when some of it is hidden.
    all: Option<Arc<Commits>>,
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
    /// Only the current branch and its base, whatever refs are hidden.
    pub focus: Option<Focus>,
}

/// What is read besides the history.
struct Around {
    tracking: Vec<Tracking>,
    is_shallow: bool,
    sparse: Option<Arc<SparseTree>>,
    operation: Option<Operation>,
    tags: Arc<Vec<TagInfo>>,
    worktrees: Arc<Vec<Worktree>>,
    submodules: Arc<Vec<Submodule>>,
    remotes: Arc<Vec<Remote>>,
    flow: Option<Arc<GitFlow>>,
}

impl Around {
    fn read(reader: &dyn RepositoryReader) -> Self {
        Self {
            // Settings that cannot be read only hide how far the remotes are.
            tracking: reader.tracking().unwrap_or_default(),
            is_shallow: reader.is_shallow(),
            sparse: reader.sparse_tree().unwrap_or_default().map(Arc::new),
            operation: reader.operation().unwrap_or_default(),
            // A tag that cannot be read still shows as a ref, only without its message.
            tags: Arc::new(reader.tags().unwrap_or_default()),
            // Worktrees that cannot be read only leave their section out.
            worktrees: Arc::new(reader.worktrees().unwrap_or_default()),
            // Submodules that cannot be read only leave their section out.
            submodules: Arc::new(reader.submodules().unwrap_or_default()),
            // Remotes that cannot be read only show through their branches.
            remotes: Arc::new(reader.remotes().unwrap_or_default()),
            flow: reader.git_flow().map(Arc::new),
        }
    }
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
fn keep(keepers: &mut [Option<Keeper>], place: usize, keeper: Keeper) {
    let kept = keepers[place].get_or_insert(keeper);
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
        Self::load_shaped(reader, &Shape::default(), None, &mut |_| {})
    }

    /// Reads the repository, laid out as asked; the commits of `old` are not read again. Without
    /// it, `first` hears of the most recent commits when the whole takes long to read.
    pub fn load_shaped(
        reader: &dyn RepositoryReader,
        shape: &Shape,
        old: Option<&Self>,
        first: &mut dyn FnMut(Self),
    ) -> Result<Self, ReadError> {
        let head = reader.head()?;
        let refs = reader.refs()?;
        let mut around = None;
        let mut show = |commits| {
            let around = around.get_or_insert_with(|| Around::read(reader));
            Self::read_around(reader, (&head, &refs), commits, shape, around)
        };
        // Nothing moved: a long history is not even gone through.
        if let Some(old) = old.filter(|old| old.leads_to_the_same(&head, &refs, reader)) {
            return Ok(show(old.all_commits().clone()));
        }
        let mut show = |history| show(Arc::new(Commits::new(history, reader.texts())));
        let history = match old {
            Some(old) => reader.history_knowing(old.all_commits().history())?,
            None => reader.history_in_two_times(None, &mut |history| first(show(history)))?,
        };
        Ok(show(history))
    }

    /// Whether these refs and this HEAD have the same history, which stops at the same place.
    fn leads_to_the_same(
        &self,
        head: &Head,
        refs: &[GitRef],
        reader: &dyn RepositoryReader,
    ) -> bool {
        let is_whole = !self.is_partial() && !self.is_shallow && !reader.is_shallow();
        is_whole && self.head == *head && self.refs == refs
    }

    /// The snapshot of a history that was just read.
    fn read_around(
        reader: &dyn RepositoryReader,
        (head, refs): (&Head, &[GitRef]),
        commits: Arc<Commits>,
        shape: &Shape,
        around: &Around,
    ) -> Self {
        let tracking = around.tracking.clone();
        let branches = Arc::new(branch_states(tracking, refs, head, commits.history()));
        let hidden = names_of(refs, &shape.hidden);
        let known = Known {
            head,
            refs,
            branches: &branches,
            remotes: &around.remotes,
            flow: around.flow.as_deref(),
        };
        let Visible {
            commits,
            all,
            focused,
        } = visible(commits, &known, &hidden, shape.focus.as_ref());
        // Those that the window shows first.
        commits.load(0..FIRST_TEXTS);
        let shown = Shown {
            hidden,
            focus: shape.focus.clone(),
            focused,
            all,
            working: shape.working,
            pinned: known_pin(refs, shape.pinned.as_deref()),
        };
        let mut snapshot = Self::build(head.clone(), refs.to_vec(), commits, branches, shown);
        snapshot.is_shallow = around.is_shallow;
        snapshot.sparse = around.sparse.clone();
        snapshot.operation = around.operation.clone();
        snapshot.tags = around.tags.clone();
        snapshot.worktrees = around.worktrees.clone();
        snapshot.submodules = around.submodules.clone();
        snapshot.remotes = around.remotes.clone();
        snapshot.flow = around.flow.clone();
        snapshot.last_branch = snapshot.branch_left(reader);
        snapshot
    }

    /// Whether the rest of the history is still being read: only its most recent commits are here.
    pub fn is_partial(&self) -> bool {
        self.commits.history().is_partial()
    }

    /// Every commit, those that only hidden refs lead to included.
    pub fn whole(&self) -> &Arc<Commits> {
        self.all.as_ref().unwrap_or(&self.commits)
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
            && self.focus == shape.focus
    }

    /// The same history, shown as asked. A long one takes time: off the UI thread.
    pub fn shaped(&self, shape: &Shape) -> Self {
        self.shown_as(Shown {
            hidden: names_of(&self.refs, &shape.hidden),
            focus: shape.focus.clone(),
            focused: None,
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
        let Visible {
            commits,
            all,
            focused,
        } = match shown.hidden == self.hidden && shown.focus == self.focus {
            true => Visible {
                commits: self.commits.clone(),
                all: self.all.clone(),
                focused: self.focused.clone(),
            },
            false => {
                let known = Known {
                    head: &self.head,
                    refs: &self.refs,
                    branches: &self.branches,
                    remotes: &self.remotes,
                    flow: self.flow.as_deref(),
                };
                let all = self.all_commits().clone();
                visible(all, &known, &shown.hidden, shown.focus.as_ref())
            }
        };
        let shown = Shown {
            all,
            focused,
            ..shown
        };
        self.rebuilt(commits, shown)
    }

    /// The same repository with other commits shown, or shown in another way.
    fn rebuilt(&self, commits: Arc<Commits>, shown: Shown) -> Self {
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
            focus: self.focus.clone(),
            focused: self.focused.clone(),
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
        let lane = self.graph.lane(row);
        let mut rows = BTreeSet::from([row]);
        loop {
            let Some(next) = self.commits.history().first_parent(row) else {
                return Some(BranchLine {
                    lane,
                    rows,
                    end: row,
                });
            };
            if self.graph.lane(next) != lane {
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
        self.all_commits().row_of(id)
    }

    /// Whether a remote branch has this commit.
    pub fn is_pushed(&self, id: &CommitId) -> bool {
        let Some(wanted) = self.place(id) else {
            return false;
        };
        let history = self.all_commits().history();
        // Children come first: nothing under the commit leads to it.
        let remotes = self.refs.iter();
        let remotes = remotes.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
        let tips = remotes.filter_map(|r| self.place(&r.target));
        let mut stack: Vec<usize> = tips.filter(|place| *place <= wanted).collect();
        let mut seen = vec![false; wanted + 1];
        while let Some(place) = stack.pop() {
            if place == wanted {
                return true;
            }
            if !std::mem::replace(&mut seen[place], true) {
                stack.extend(history.parent_rows(place).filter(|place| *place <= wanted));
            }
        }
        false
    }

    pub fn has_working(&self) -> bool {
        self.graph.working().is_some()
    }

    pub fn working_row(&self) -> Option<&GraphRow> {
        self.graph.working()
    }

    pub fn working_dotted(&self) -> Dotted {
        Dotted {
            outgoing: true,
            lanes: Vec::new(),
        }
    }

    /// What the graph is reduced to, when it is.
    pub fn focused(&self) -> Option<&Focused> {
        self.focused.as_deref()
    }

    /// How many commits the merge of this row hides.
    pub fn folded(&self, row: usize) -> usize {
        let counts = self.focused().map(|focused| &focused.folded);
        counts
            .and_then(|counts| counts.get(&row).copied())
            .unwrap_or_default()
    }

    /// Whether the graph shows the commit of a ref.
    pub fn shows(&self, git_ref: &GitRef) -> bool {
        self.row_of(&git_ref.target).is_some()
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
        commits: Arc<Commits>,
        branches: Arc<HashMap<String, BranchState>>,
        shown: Shown,
    ) -> Self {
        let Shown {
            hidden,
            focus,
            focused,
            all,
            working,
            pinned,
        } = shown;
        let visible: Vec<GitRef> = refs
            .iter()
            .filter(|r| focused.is_some() || !hidden.contains(&r.name))
            .cloned()
            .collect();
        let history = commits.history();
        let pin = refs.iter().find(|r| Some(&r.full_name) == pinned.as_ref());
        let pin = pin.map(|r| &r.target);
        let tips = Tips {
            head: head.target(),
            pinned: pin.filter(|tip| history.is_partial() || history.row_of(tip).is_some()),
            working,
            folded: focused.is_some(),
        };
        let graph = Graph::new(history.clone(), tips);
        let stash_rows: HashSet<usize> = visible
            .iter()
            .filter(|r| r.kind == RefKind::Stash)
            .filter_map(|r| history.row_of(&r.target))
            .collect();
        let stash_links = stash_links(&stash_rows, history, &graph);
        let labels = labels_by_row(&visible, &head, history);
        Self {
            head,
            refs,
            commits,
            graph,
            labels,
            operation: None,
            tags: Arc::default(),
            worktrees: Arc::default(),
            submodules: Arc::default(),
            remotes: Arc::default(),
            is_shallow: false,
            sparse: None,
            flow: None,
            last_branch: None,
            stash_rows,
            stash_links,
            branches,
            hidden,
            focus,
            focused,
            all,
            in_head: OnceLock::new(),
            lone: OnceLock::new(),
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
        let before = old.all_commits().history();
        let head = old.head.target();
        let mut kept: Vec<usize> = head.and_then(|id| self.place(id)).into_iter().collect();
        // A rebase leaves the old commits behind: their nearest ancestors still here stand for them.
        let gone = head.filter(|_| kept.is_empty());
        let mut stack: Vec<usize> = gone.and_then(|id| before.row_of(id)).into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(row) = stack.pop() {
            if !seen.insert(row) {
                continue;
            }
            match self.place(&before.id(row)) {
                Some(place) => kept.push(place),
                None => stack.extend(before.parent_rows(row)),
            }
        }
        let from = from.and_then(|name| self.refs.iter().find(|r| r.full_name == name));
        let from = from.map(|r| &r.target).or(self.head.target());
        let from = from.and_then(|id| self.place(id));
        from.map_or(0, |from| {
            divergence(self.all_commits().history(), from, &kept).0
        })
    }

    /// Merges of the current branch that the one it follows does not have, and that brought other
    /// commits than those of that one.
    pub fn own_merges(&self) -> usize {
        let upstream = self.head_state().and_then(|s| s.tracking.upstream.as_ref());
        let upstream = upstream
            .and_then(|upstream| self.refs.iter().find(|r| r.full_name == upstream.full_name))
            .and_then(|upstream| self.place(&upstream.target));
        let head = self.head.target().and_then(|id| self.place(id));
        let (Some(head), Some(upstream)) = (head, upstream) else {
            return 0;
        };
        let history = self.all_commits().history();
        let own: HashSet<usize> = own_rows(history, &[head], &[upstream])
            .into_iter()
            .collect();
        let brings_own = |row: &&usize| {
            let mut others = history.parents(**row).iter().skip(1);
            others.any(|parent| own.contains(&(*parent as usize)))
        };
        own.iter().filter(brings_own).count()
    }

    /// Commits that only these branches keep, by full name, newest first: a stash does not count.
    pub fn only_on(&self, branches: &[&str]) -> Picked<'_> {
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
        let history = self.all_commits().history();
        let mut keepers: Vec<Option<Keeper>> = vec![None; history.len()];
        if let Head::Detached { target } = &self.head
            && let Some(place) = self.place(target)
        {
            keep(&mut keepers, place, Keeper::Several);
        }
        let refs = self.refs.iter().enumerate();
        for (i, git_ref) in refs.filter(|(_, r)| r.kind != RefKind::Stash) {
            if let Some(place) = self.place(&git_ref.target) {
                keep(&mut keepers, place, Keeper::Ref(i));
            }
        }
        let mut counts = HashMap::new();
        for place in 0..history.len() {
            let Some(keeper) = keepers[place] else {
                continue;
            };
            for parent in history.parent_rows(place) {
                keep(&mut keepers, parent, keeper);
            }
            if let Keeper::Ref(i) = keeper {
                *counts.entry(self.refs[i].full_name.clone()).or_default() += 1;
            }
        }
        counts
    }

    /// Commits that only a HEAD on no branch keeps, newest first: a stash does not count.
    pub fn on_no_branch(&self) -> Picked<'_> {
        let Head::Detached { target } = &self.head else {
            return self.only_reached(&[], &[]);
        };
        let refs = self.refs.iter().filter(|r| r.kind != RefKind::Stash);
        let kept: Vec<&CommitId> = refs.map(|r| &r.target).collect();
        self.only_reached(&[target], &kept)
    }

    /// Commits `theirs` has and `ours` does not, newest first.
    pub fn only_in(&self, theirs: &CommitId, ours: &CommitId) -> Picked<'_> {
        self.only_reached(&[theirs], &[ours])
    }

    fn only_reached(&self, theirs: &[&CommitId], ours: &[&CommitId]) -> Picked<'_> {
        let places = |ids: &[&CommitId]| -> Vec<usize> {
            ids.iter().filter_map(|id| self.place(id)).collect()
        };
        let commits = self.all_commits();
        let rows = own_rows(commits.history(), &places(theirs), &places(ours));
        Picked::new(commits, rows)
    }

    /// The commits `id` comes from, with itself; the ones of hidden refs too.
    pub fn history_of(&self, id: &CommitId) -> Marked<'_> {
        Marked::new(self.all_commits(), self.places_from(Some(id)))
    }

    /// For each place of the whole history, whether the commit there is `id` or an ancestor of it.
    fn places_from(&self, id: Option<&CommitId>) -> Vec<bool> {
        let place = id.and_then(|id| self.place(id));
        self.all_commits().history().reached(place)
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

    /// Every commit read, the hidden branches' included.
    pub fn all_commits(&self) -> &Arc<Commits> {
        self.all.as_ref().unwrap_or(&self.commits)
    }

    /// Whether HEAD has the commit in its history.
    pub fn is_in_head(&self, id: &CommitId) -> bool {
        self.place(id)
            .is_some_and(|place| self.is_place_in_head(place))
    }

    /// The same for the commit in this row of the whole history.
    pub fn is_place_in_head(&self, place: usize) -> bool {
        let read = || self.places_from(self.head.target());
        self.in_head.get_or_init(read)[place]
    }

    /// Whether a ref reaches the commit, hidden from the graph or not.
    pub fn knows(&self, id: &CommitId) -> bool {
        self.place(id).is_some()
    }

    /// The names given to the stashes; those without any are left out.
    pub fn stash_names(&self) -> HashMap<CommitId, String> {
        let stashes = self.refs.iter().filter(|r| r.kind == RefKind::Stash);
        let stashes = stashes.filter_map(|r| self.all_commits().find(&r.target));
        let named = stashes.filter(|commit| !commit.summary.starts_with("WIP on "));
        named
            .map(|c| (c.id.clone(), display_summary(&c.summary, true).to_owned()))
            .collect()
    }

    pub fn row_of(&self, id: &CommitId) -> Option<usize> {
        self.commits.row_of(id)
    }

    pub fn head_row(&self) -> Option<usize> {
        self.head.target().and_then(|id| self.row_of(id))
    }

    /// Names shown next to a commit: branches, then tags.
    pub fn labels(&self, row: usize) -> &[RefLabel] {
        self.labels.get(&row).map_or(&[], Vec::as_slice)
    }

    pub fn is_stash(&self, row: usize) -> bool {
        self.stash_rows.contains(&row)
    }

    pub fn dotted(&self, row: usize) -> Dotted {
        let mut lanes = self.stash_links.get(&row).cloned().unwrap_or_default();
        let above_head = match self.head_row() {
            Some(head) => row <= head,
            // HEAD is further down, not read yet.
            None => self.is_partial(),
        };
        let working = self.graph.working().filter(|_| above_head);
        lanes.extend(working.map(|w| w.lane));
        Dotted {
            outgoing: self.is_stash(row),
            lanes,
        }
    }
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

/// The commits that the graph shows.
struct Visible {
    commits: Arc<Commits>,
    /// Every one of them, when some are left out.
    all: Option<Arc<Commits>>,
    focused: Option<Arc<Focused>>,
}

/// Leaves out what the hidden refs alone reach, or what is not of the current branch.
fn visible(
    all: Arc<Commits>,
    known: &Known,
    hidden: &HashSet<String>,
    focus: Option<&Focus>,
) -> Visible {
    let reduced = focus.and_then(|focus| reduce(all.history(), known, focus));
    let (commits, focused) = match reduced {
        Some((keep, focused)) => (all.only(&keep), Some(Arc::new(focused))),
        None if hidden.is_empty() => {
            return Visible {
                commits: all,
                all: None,
                focused: None,
            };
        }
        None => (reachable(&all, known.refs, hidden, known.head), None),
    };
    Visible {
        commits: Arc::new(commits),
        all: Some(all),
        focused,
    }
}

/// Commits reachable from the visible refs (and a detached HEAD), in their original order.
fn reachable(all: &Commits, refs: &[GitRef], hidden: &HashSet<String>, head: &Head) -> Commits {
    let detached = match head {
        Head::Detached { target } => Some(target),
        _ => None,
    };
    let tips = refs.iter().filter(|r| !hidden.contains(&r.name));
    let tips = tips.map(|r| &r.target).chain(detached);
    let tips = tips.filter_map(|id| all.row_of(id));
    all.only(&all.history().reached(tips))
}

/// A stash's lane, from the row under it down to its base commit (or the bottom if it is missing).
fn stash_links(
    stash_rows: &HashSet<usize>,
    history: &History,
    graph: &Graph,
) -> HashMap<usize, Vec<usize>> {
    let mut links: HashMap<usize, Vec<usize>> = HashMap::new();
    for &stash in stash_rows {
        let base = history.first_parent(stash).unwrap_or(graph.len() - 1);
        for row in stash + 1..=base {
            links.entry(row).or_default().push(graph.lane(stash));
        }
    }
    for lanes in links.values_mut() {
        lanes.sort_unstable();
    }
    links
}

/// Head branch first, then other branches by name, then tags by name; stashes get none.
fn labels_by_row(refs: &[GitRef], head: &Head, history: &History) -> HashMap<usize, Vec<RefLabel>> {
    let head_branch = match head {
        Head::Branch { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut branches: HashMap<usize, Vec<RefLabel>> = HashMap::new();
    let mut tags: HashMap<usize, Vec<RefLabel>> = HashMap::new();

    for git_ref in refs.iter().filter(|r| r.kind == RefKind::LocalBranch) {
        if let Some(row) = history.row_of(&git_ref.target) {
            branches.entry(row).or_default().push(RefLabel {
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
        let Some(row) = history.row_of(&git_ref.target) else {
            continue;
        };
        let text = git_ref
            .name
            .strip_prefix(&format!("{remote}/"))
            .unwrap_or(&git_ref.name)
            .to_owned();
        let here = branches.entry(row).or_default();
        let same_local = here.iter_mut().find(|l| {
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
            None => here.push(RefLabel {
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
        if let Some(row) = history.row_of(&git_ref.target) {
            tags.entry(row).or_default().push(RefLabel {
                text: git_ref.name.clone(),
                kind: LabelKind::Tag,
            });
        }
    }

    let detached = match head {
        Head::Detached { target } => history.row_of(target),
        _ => None,
    };

    for branches in branches.values_mut() {
        branches.sort_by(|a, b| {
            let is_head = |l: &RefLabel| matches!(l.kind, LabelKind::Branch { head: true, .. });
            is_head(b)
                .cmp(&is_head(a))
                .then_with(|| a.text.cmp(&b.text))
        });
    }
    let mut labels = branches;
    if let Some(row) = detached {
        let head = RefLabel {
            text: "HEAD".to_owned(),
            kind: LabelKind::Head,
        };
        labels.entry(row).or_default().insert(0, head);
    }
    for (row, mut tags) in tags {
        tags.sort_by(|a, b| newest_first(&a.text, &b.text));
        labels.entry(row).or_default().extend(tags);
    }
    labels
}
