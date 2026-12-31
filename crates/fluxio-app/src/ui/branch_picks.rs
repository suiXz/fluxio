//! Several branches chosen in the left panel, to be deleted together.

use std::collections::BTreeSet;

use fluxio_core::{GitRef, RefKind};
use fluxio_git::actions::GitAction;
use fluxio_git::delete_branches::{BranchAt, NotDeleted, Place};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, Hsla, Modifiers, TestSupportExt, WeakEntity, Window, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::delete_branch::name_there;
use super::form;
use super::repo_view::RepoView;
use super::shortcuts::adding_key;
use super::signs::Sign;
use crate::model::ref_tree::PanelRow;

/// Tallest list of a window: more is scrolled.
const LIST_HEIGHT: f32 = 260.;

/// The local branches chosen, by name.
#[derive(Default)]
pub(super) struct BranchPicks {
    names: BTreeSet<String>,
    /// Where a range starts: the last branch clicked.
    from: Option<String>,
}

/// Asks before several branches are deleted.
pub struct DeletePrompt {
    here: Vec<BranchAt>,
    /// Those that the same names have on remotes.
    there: Vec<BranchAt>,
    /// Whether these go too.
    with_remote: bool,
    /// The branches that stay, open in a worktree.
    in_use: Vec<String>,
}

/// What becomes of the commits of a branch once it is deleted.
enum Fate {
    Merged,
    /// Another branch, or a tag, has them.
    Elsewhere,
    /// This many are only there.
    Lost(usize),
    /// It stays, open in the worktree of this name.
    InUse(String),
}

impl Fate {
    fn sign(&self) -> Sign {
        match self {
            Fate::Merged | Fate::Elsewhere => Sign::Check,
            Fate::Lost(_) => Sign::Alert,
            Fate::InUse(_) => Sign::Remove,
        }
    }

    fn color(&self, cx: &App) -> Hsla {
        match self {
            Fate::Merged | Fate::Elsewhere => cx.theme().success,
            Fate::Lost(_) => cx.theme().warning,
            Fate::InUse(_) => cx.theme().muted_foreground,
        }
    }

    fn text(&self, head: &str) -> String {
        match self {
            Fate::Merged => t!("branches.merged", name = head),
            Fate::Elsewhere => t!("branches.elsewhere"),
            Fate::Lost(1) => t!("branches.lost.one", count = 1),
            Fate::Lost(count) => t!("branches.lost.other", count = count),
            Fate::InUse(folder) => t!("branches.in_use", name = folder),
        }
        .into_owned()
    }
}

impl RepoView {
    pub fn picked_branches(&self) -> impl Iterator<Item = &GitRef> {
        let refs = self.snapshot().into_iter().flat_map(|s| s.refs.iter());
        refs.filter(|r| r.kind == RefKind::LocalBranch && self.is_picked(r))
    }

    pub(super) fn is_picked(&self, git_ref: &GitRef) -> bool {
        git_ref.kind == RefKind::LocalBranch && self.branch_picks.names.contains(&git_ref.name)
    }

    pub(super) fn has_several_branches(&self) -> bool {
        self.branch_picks.names.len() > 1
    }

    fn can_be_picked(&self, git_ref: &GitRef) -> bool {
        git_ref.kind == RefKind::LocalBranch && !self.is_current_ref(git_ref)
    }

    /// Adds or takes out a branch, or takes all those up to it; says whether the click was that.
    pub(super) fn pick_branch(
        &mut self,
        git_ref: &GitRef,
        keys: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        if !keys.shift && !keys.secondary(cx) {
            let is_one = self.can_be_picked(git_ref);
            self.branch_picks = BranchPicks {
                names: BTreeSet::new(),
                from: is_one.then(|| git_ref.name.clone()),
            };
            cx.notify();
            return false;
        }
        if !self.can_be_picked(git_ref) {
            return true;
        }
        let name = git_ref.name.clone();
        match self.branch_picks.from.clone().filter(|_| keys.shift) {
            Some(from) => {
                let range = self.branches_between(&from, &name);
                self.branch_picks.names.extend(range);
            }
            None => {
                let names = &mut self.branch_picks.names;
                if !names.remove(&name) {
                    names.insert(name.clone());
                }
                self.branch_picks.from = Some(name);
            }
        }
        cx.notify();
        true
    }

    /// The branches shown between two of them, with both.
    fn branches_between(&self, from: &str, to: &str) -> Vec<String> {
        let rows = self.cached_refs_rows();
        let shown: Vec<&GitRef> = rows
            .iter()
            .filter_map(|row| match row {
                PanelRow::Leaf { git_ref, .. } if self.can_be_picked(git_ref) => Some(git_ref),
                _ => None,
            })
            .collect();
        let place = |name: &str| shown.iter().position(|r| r.name == name);
        let to_place = place(to);
        // The first one may be folded or filtered out since.
        let (Some(a), Some(b)) = (place(from).or(to_place), to_place) else {
            return Vec::new();
        };
        let range = shown[a.min(b)..=a.max(b)].iter();
        range.map(|r| r.name.clone()).collect()
    }

    /// The branches whose commits are all in the current one, but for the main branches.
    fn merged_branches(&self) -> Vec<&GitRef> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let mains = snapshot.remotes.iter();
        let mains: Vec<&str> = mains
            .filter_map(|remote| remote.default_branch.as_deref())
            .chain(["main", "master"])
            .collect();
        let refs = snapshot.refs.iter().filter(|r| self.can_be_picked(r));
        refs.filter(|r| !mains.contains(&r.name.as_str()) && self.busy_worktree(r).is_none())
            .filter(|r| snapshot.is_in_head(&r.target))
            .collect()
    }

    pub(super) fn has_merged_branches(&self) -> bool {
        !self.merged_branches().is_empty()
    }

    pub fn pick_merged(&mut self, cx: &mut Context<Self>) {
        if self.waits_for_history(cx) {
            return;
        }
        let merged = self.merged_branches().into_iter();
        let names = merged.map(|r| r.name.clone()).collect();
        self.branch_picks = BranchPicks { names, from: None };
        cx.notify();
    }

    pub(super) fn leave_branches(&mut self, cx: &mut Context<Self>) {
        self.branch_picks = BranchPicks::default();
        cx.notify();
    }

    /// Forgets the branches that are gone, or that are now the current one.
    pub(super) fn keep_picked_branches(&mut self) {
        let left = self.picked_branches().filter(|r| self.can_be_picked(r));
        self.branch_picks.names = left.map(|r| r.name.clone()).collect();
    }

    fn fate(&self, git_ref: &GitRef) -> Fate {
        if let Some(path) = self.busy_worktree(git_ref) {
            let folder = path.file_name().unwrap_or(path.as_os_str());
            return Fate::InUse(folder.to_string_lossy().into_owned());
        }
        let Some(snapshot) = self.snapshot() else {
            return Fate::Elsewhere;
        };
        if snapshot.is_in_head(&git_ref.target) {
            return Fate::Merged;
        }
        // Asked for every branch chosen, each time the window is drawn.
        match snapshot.count_only_on(&git_ref.full_name) {
            0 => Fate::Elsewhere,
            count => Fate::Lost(count),
        }
    }

    pub fn ask_delete_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits_for_history(cx) {
            return;
        }
        let picked: Vec<&GitRef> = self.picked_branches().collect();
        let (in_use, picked): (Vec<_>, Vec<_>) = picked
            .into_iter()
            .partition(|r| self.busy_worktree(r).is_some());
        let there = picked.iter().filter_map(|r| {
            let there = self.remote_of_same_name(r)?;
            let (remote, name) = name_there(there)?;
            Some(BranchAt {
                name: name.to_owned(),
                at: there.target.clone(),
                place: Place::There {
                    remote: remote.to_owned(),
                },
            })
        });
        let there = there.collect();
        let here = picked.iter().map(|r| BranchAt {
            name: r.name.clone(),
            at: r.target.clone(),
            place: Place::Here { upstream: None },
        });
        let prompt = DeletePrompt {
            here: here.collect(),
            there,
            with_remote: false,
            in_use: in_use.into_iter().map(|r| r.name.clone()).collect(),
        };
        self.focus_center(window, cx);
        self.prompt = Some(Prompt::DeleteBranches(prompt));
        cx.notify();
    }

    /// How many commits no branch would have any more.
    fn count_lost_with(&self, prompt: &DeletePrompt) -> usize {
        let there = prompt.there.iter().filter(|_| prompt.with_remote);
        let names: Vec<String> = prompt.here.iter().chain(there).map(full_name).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let Some(snapshot) = self.snapshot() else {
            return 0;
        };
        let mut chosen = snapshot.refs.iter();
        // The current branch, which stays, has them all: no need to go through the history.
        let is_kept =
            |r: &GitRef| !names.contains(&r.full_name.as_str()) || snapshot.is_in_head(&r.target);
        match chosen.all(is_kept) {
            true => 0,
            false => snapshot.only_on(&names).len(),
        }
    }

    /// What was deleted, and which branches could not be.
    pub(super) fn branches_deleted(&self) -> Option<(String, String)> {
        let (gone, stay) = self.deleted_together()?;
        let here = gone
            .iter()
            .filter(|b| matches!(b.place, Place::Here { .. }));
        let title = match here.count() {
            // Only on their remote.
            0 => t!("branches.done.none"),
            1 => t!("branches.done.one", count = 1),
            count => t!("branches.done.other", count = count),
        };
        let text = match stay {
            [] => t!("branches.done.text").into_owned(),
            [one] => t!(
                "branches.stays.one",
                name = one.branch.shown(),
                said = self.said_of(one)
            )
            .into_owned(),
            several => {
                let names: Vec<String> = several.iter().map(|one| one.branch.shown()).collect();
                let said = self.said_of(&several[0]);
                t!(
                    "branches.stays.other",
                    names = names.join(", "),
                    said = said
                )
                .into_owned()
            }
        };
        Some((title.into_owned(), text))
    }

    fn said_of(&self, one: &NotDeleted) -> String {
        match &one.failure.problem {
            Some(problem) => self.explain(problem),
            None => one.failure.message.trim().to_owned(),
        }
    }
}

fn full_name(branch: &BranchAt) -> String {
    match &branch.place {
        Place::Here { .. } => format!("refs/heads/{}", branch.name),
        Place::There { remote } => format!("refs/remotes/{remote}/{}", branch.name),
    }
}

impl DeletePrompt {
    /// What the window does; nothing when every branch chosen stays.
    pub(super) fn action(&self) -> Option<GitAction> {
        // The remote ones first: a branch stays here when it cannot leave its remote.
        let there = self.there.iter().filter(|_| self.with_remote);
        let branches: Vec<BranchAt> = there.chain(&self.here).cloned().collect();
        (!self.here.is_empty()).then_some(GitAction::DeleteBranches { branches })
    }
}

fn count_text(count: usize) -> String {
    match count {
        1 => t!("branches.delete.one", count = 1).into_owned(),
        _ => t!("branches.delete.other", count = count).into_owned(),
    }
}

/// Each branch, with what becomes of its commits.
fn list(view: &RepoView, names: &[&str], cx: &App) -> impl IntoElement {
    let head = view.head_name();
    let (line, muted) = (cx.theme().border, cx.theme().muted_foreground);
    let picked = view
        .picked_branches()
        .filter(|r| names.contains(&r.name.as_str()));
    let rows: Vec<AnyElement> = picked
        .enumerate()
        .map(|(i, git_ref)| {
            let fate = view.fate(git_ref);
            let text = fate.text(&head);
            div()
                .id(("picked-branch", i))
                .test_support()
                .aria_label(format!("{} — {text}", git_ref.name))
                .flex()
                .gap_2()
                .py_1()
                .border_t_1()
                .border_color(line)
                .child(
                    div()
                        .flex_none()
                        .text_color(fate.color(cx))
                        .child(fate.sign().leading()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(git_ref.name.clone()))
                        .child(div().text_xs().text_color(muted).child(text)),
                )
                .into_any_element()
        })
        .collect();
    div()
        .id("picked-branches")
        .min_h_0()
        .overflow_y_scroll()
        .children(rows)
}

/// The branches chosen, in the side panel.
pub(super) fn render(
    view: &RepoView,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let names: Vec<&str> = view.picked_branches().map(|r| r.name.as_str()).collect();
    let count = names.len();
    let free = view
        .picked_branches()
        .filter(|r| view.busy_worktree(r).is_none())
        .count();
    let heading = t!("branches.picked", count = count);
    let muted = cx.theme().muted_foreground;
    let look = match free {
        0 => Look::Off,
        _ => Look::Plain,
    };
    panel
        .child(
            div()
                .flex_none()
                .child(
                    div()
                        .id("branches-title")
                        .test_support()
                        .aria_label(heading.clone())
                        .font_weight(FontWeight::MEDIUM)
                        .child(heading),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("branches.hint", key = adding_key(cx))),
                ),
        )
        .child(list(view, &names, cx))
        .child(button(
            "branches-delete",
            count_text(free) + "…",
            look,
            cx,
            |view, window, cx| view.ask_delete_picked(window, cx),
        ))
        .child(button(
            "branches-leave",
            t!("branches.leave"),
            Look::Plain,
            cx,
            |view, _, cx| view.leave_branches(cx),
        ))
        .into_any_element()
}

/// The window that asks before the branches are deleted.
pub(super) fn card(
    view: &RepoView,
    prompt: &DeletePrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
    let names: Vec<&str> = prompt.here.iter().map(|b| b.name.as_str()).collect();
    let signs = |id: &'static str, text: String| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .flex()
            .gap_2()
            .text_color(warning)
            .child(Sign::Alert.leading())
            .child(div().flex_1().min_w_0().child(text))
    };
    let in_use = (!prompt.in_use.is_empty()).then(|| {
        let names = prompt.in_use.join(", ");
        let text = match prompt.in_use.len() {
            1 => t!("branches.stays_here.one", names = names),
            _ => t!("branches.stays_here.other", names = names),
        };
        signs("branches-in-use", text.into_owned())
    });
    let lost = match view.count_lost_with(prompt) {
        0 => None,
        1 => Some(t!("branches.lose.one", count = 1)),
        count => Some(t!("branches.lose.other", count = count)),
    };
    let lost = lost.map(|text| signs("branches-lost", text.into_owned()));
    let with_remote = (!prompt.there.is_empty()).then(|| {
        let mut remotes: Vec<String> = prompt.there.iter().map(remote_name).collect();
        remotes.dedup();
        let count = prompt.there.len();
        let label = t!(
            "branches.with_remote",
            name = remotes.join(", "),
            count = count
        );
        let label = label.into_owned();
        div()
            .id("branches-remote")
            .test_support()
            .aria_label(form::marked(&label, prompt.with_remote))
            .child(
                Checkbox::new(("branches-remote", 0usize))
                    .label(label)
                    .checked(prompt.with_remote)
                    .disabled(view.is_acting())
                    .on_click(cx.listener(|view, with: &bool, _, cx| {
                        if let Some(Prompt::DeleteBranches(prompt)) = &mut view.prompt {
                            prompt.with_remote = *with;
                            cx.notify();
                        }
                    })),
            )
    });
    let look = match prompt.here.is_empty() {
        true => Look::Off,
        false => Look::Danger,
    };
    let asked = match prompt.here.len() {
        1 => t!("branches.ask.one", count = 1),
        count => t!("branches.ask.other", count = count),
    };
    card.child(title(asked))
        .child(
            div()
                .max_h(px(LIST_HEIGHT))
                .flex()
                .flex_col()
                .child(list(view, &names, cx)),
        )
        .children(in_use)
        .children(lost)
        .children(with_remote)
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child(t!("branches.undo_note")),
        )
        .child(buttons([
            button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            button(
                "prompt-confirm",
                t!("branch.delete.confirm"),
                look,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

fn remote_name(branch: &BranchAt) -> String {
    match &branch.place {
        Place::There { remote } => remote.clone(),
        Place::Here { .. } => String::new(),
    }
}

/// Right-click menu of several branches: only what applies to all of them.
pub(super) fn menu(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let free = view.upgrade().map_or(0, |view| {
        let view = view.read(cx);
        let picked = view.picked_branches();
        picked.filter(|r| view.busy_worktree(r).is_none()).count()
    });
    let (delete, leave) = (view.clone(), view.clone());
    menu.item(
        PopupMenuItem::new(count_text(free) + "…")
            .disabled(free == 0)
            .on_click(move |_, window, cx| {
                let _ = delete.update(cx, |view, cx| view.ask_delete_picked(window, cx));
            }),
    )
    .item(
        PopupMenuItem::new(t!("branches.leave")).on_click(move |_, _, cx| {
            let _ = leave.update(cx, |view, cx| view.leave_branches(cx));
        }),
    )
}
