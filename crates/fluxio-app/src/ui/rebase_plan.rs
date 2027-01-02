//! The plan of an interactive rebase, arranged in place of the graph before git runs it.

use std::collections::HashMap;

use fluxio_core::{CommitId, Head, OperationKind, RebaseAction, RebasePlan};
use fluxio_git::actions::GitAction;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, Context, Entity, FocusHandle, KeyDownEvent, Render, SharedString, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::marks::Mark;
use super::move_commit::moved_message;
use super::picking::{Pick, PickEntry};
use super::rebase_forecast::{self, PlanForecast};
use super::repo_view::RepoView;
use super::shortcuts::written;
use super::theme::{code_font, muted_on, selection, skin};
use super::zoomed;
use crate::i18n::explain_read_error;

/// Actions offered in the plan.
const OFFERED: [RebaseAction; 6] = RebaseAction::ALL;

/// The plan being arranged, and its chosen row.
pub struct OpenPlan {
    pub plan: RebasePlan,
    pub selected: usize,
    pub focus: FocusHandle,
    /// Where the commits go: the base itself, or the tip of another branch, by its name.
    pub onto: CommitId,
    pub onto_name: Option<String>,
    /// Whether the other branches on these commits move with them.
    pub move_branches: bool,
    /// The message box of each group that gets a message, by its first commit, with the text it
    /// was given: it follows the group while the user has not typed in it.
    editors: HashMap<CommitId, (Entity<TextareaState>, String)>,
    pub(super) forecast: PlanForecast,
}

/// A row being moved with the mouse; also what follows the pointer.
#[derive(Clone)]
struct DraggedStep {
    from: usize,
    text: SharedString,
}

impl Render for DraggedStep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(self.text.clone())
    }
}

impl OpenPlan {
    /// Something to do: a changed plan, or another place to replay it, and no problem.
    pub fn can_start(&self) -> bool {
        let moves = self.plan.is_changed() || self.onto != self.plan.base;
        moves && self.plan.problems().is_empty()
    }
}

impl RepoView {
    /// The commit menu entry that rebases the current branch from `id`.
    pub fn rebase_entry(&self, id: &CommitId) -> PickEntry {
        PickEntry {
            label: t!("rebase.menu", head = self.head_name()).into_owned(),
            reason: self.rebase_reason(id),
            pick: Pick::Rebase(id.clone()),
        }
    }

    /// Reword, squash, fixup and drop of one commit: the plan opens already set.
    pub fn rebase_shortcuts(&self, id: &CommitId) -> Vec<PickEntry> {
        let parent = |id: &CommitId| {
            self.commit_by_id(id)
                .and_then(|c| c.parents.first().cloned())
        };
        let first = || Some(t!("rebase.first_commit").into_owned());
        let entry = |label: String, base: Option<CommitId>, action| match base {
            Some(base) => PickEntry {
                label,
                reason: self.rebase_reason(&base),
                pick: Pick::RebaseWith {
                    base,
                    commit: id.clone(),
                    action,
                },
            },
            None => PickEntry {
                label,
                reason: first(),
                pick: Pick::Rebase(id.clone()),
            },
        };
        let before = parent(id);
        let before_before = before.as_ref().and_then(parent);
        vec![
            entry(
                t!("rebase.reword_menu").into_owned(),
                before.clone(),
                RebaseAction::Reword,
            ),
            entry(
                t!("rebase.squash_menu").into_owned(),
                before_before.clone(),
                RebaseAction::Squash,
            ),
            entry(
                t!("rebase.fixup_menu").into_owned(),
                before_before,
                RebaseAction::Fixup,
            ),
            entry(
                t!("rebase.drop_menu").into_owned(),
                before,
                RebaseAction::Drop,
            ),
        ]
    }

    /// Why the commits after `id` cannot be rebased, read from the graph already loaded.
    pub(super) fn rebase_reason(&self, id: &CommitId) -> Option<String> {
        let snapshot = self.snapshot()?;
        if snapshot.operation.is_some() {
            return Some(t!("pick.busy").into_owned());
        }
        let Head::Branch { target: head, .. } = &snapshot.head else {
            return Some(t!("rebase.detached").into_owned());
        };
        self.reading_reason()
            .or_else(|| self.replay_reason(head, &self.head_name(), id))
    }

    /// Why the commits of the branch `name`, on `head`, cannot be replayed from `id`.
    fn replay_reason(&self, head: &CommitId, name: &str, id: &CommitId) -> Option<String> {
        if head == id {
            return Some(t!("rebase.is_head").into_owned());
        }
        let snapshot = self.snapshot()?;
        let history = snapshot.commits.history();
        let mut current = history.row_of(head);
        while let Some(row) = current {
            if history.id_str(row) == id.as_str() {
                return None;
            }
            if history.parents(row).len() > 1 {
                return Some(t!("rebase.merge_in_range").into_owned());
            }
            current = history.first_parent(row);
        }
        Some(t!("pick.not_in", name = name).into_owned())
    }

    /// The first line of a commit's message, when the graph has it.
    pub(super) fn commit_title(&self, id: &CommitId) -> Option<String> {
        self.commit_by_id(id).map(|c| c.summary.clone())
    }

    fn commit_by_id(&self, id: &CommitId) -> Option<&fluxio_core::Commit> {
        let snapshot = self.snapshot()?;
        snapshot.commits.find(id)
    }

    pub fn rebase_plan(&self) -> Option<&RebasePlan> {
        self.center.plan().map(|open| &open.plan)
    }

    pub fn plan_selection(&self) -> Option<usize> {
        self.center.plan().map(|open| open.selected)
    }

    /// Shows the commits after `base` in place of the graph.
    pub fn open_plan(&mut self, base: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_plan_onto(base.clone(), base, None, window, cx);
    }

    /// The plan of the commits after `base`, to be replayed on `onto`.
    fn open_plan_onto(
        &mut self,
        base: CommitId,
        onto: CommitId,
        onto_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waits_for_history(cx) {
            return;
        }
        match self.reader.rebase_plan(&base) {
            Ok(plan) if !plan.steps.is_empty() => {
                if !self.leave_file(cx) {
                    return;
                }
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                self.center.show_plan(OpenPlan {
                    plan,
                    selected: 0,
                    focus,
                    onto,
                    onto_name,
                    move_branches: false,
                    editors: HashMap::new(),
                    forecast: PlanForecast::default(),
                });
                self.rehearse_plan(cx);
                self.show_step(0, cx);
            }
            Ok(_) => {}
            Err(err) => {
                let title = t!("rebase.failed").into_owned();
                self.show_failure(title, explain_read_error(&err), cx);
            }
        }
        cx.notify();
    }

    /// Opens the plan with `commit` already given `action`, and chosen.
    pub fn open_plan_with(
        &mut self,
        base: CommitId,
        commit: &CommitId,
        action: RebaseAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_plan(base, window, cx);
        let index = self.center.plan().and_then(|open| {
            open.plan
                .steps
                .iter()
                .position(|step| &step.commit == commit)
        });
        if let Some(index) = index {
            self.set_step_action(index, action, cx);
            self.select_step(index, cx);
        }
    }

    /// Opens the plan with several commits already joined to the oldest, or dropped.
    pub fn open_plan_gathered(
        &mut self,
        base: CommitId,
        commits: &[CommitId],
        action: RebaseAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_plan(base, window, cx);
        let Some(open) = self.center.plan_mut() else {
            return;
        };
        open.plan.gather(commits, action);
        let mut steps = open.plan.steps.iter();
        let first = steps.position(|step| commits.contains(&step.commit));
        self.rehearse_plan(cx);
        if let Some(index) = first {
            self.select_step(index, cx);
        }
    }

    /// Chooses a row and shows its commit in the detail panel.
    pub fn select_step(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(open) = self.center.plan_mut() else {
            return;
        };
        if index >= open.plan.steps.len() {
            return;
        }
        open.selected = index;
        self.show_step(index, cx);
        cx.notify();
    }

    fn show_step(&mut self, index: usize, cx: &mut Context<Self>) {
        let open = self.center.plan();
        let Some(id) = open.map(|open| open.plan.steps[index].commit.clone()) else {
            return;
        };
        let row = self.snapshot().and_then(|s| s.row_of(&id));
        if let Some(row) = row {
            self.select_row(row, cx);
        }
    }

    pub fn set_step_action(&mut self, index: usize, action: RebaseAction, cx: &mut Context<Self>) {
        if let Some(open) = self.center.plan_mut() {
            open.plan.set_action(index, action);
            self.rehearse_plan(cx);
            cx.notify();
        }
    }

    /// Moves a row, keeping it chosen.
    pub fn move_step(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Some(open) = self.center.plan_mut() else {
            return;
        };
        if open.plan.move_to(from, to) {
            open.selected = to;
            self.rehearse_plan(cx);
            cx.notify();
        }
    }

    /// Hands the plan to git, then shows the graph again.
    pub fn start_rebase(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.center.plan() else {
            return;
        };
        if self.is_acting() || !open.can_start() {
            return;
        }
        let (plan, onto) = (open.plan.clone(), open.onto.clone());
        let branches = match open.move_branches {
            true => self.branches_on_plan(),
            false => Vec::new(),
        };
        self.close_plan(cx);
        self.run_action(
            GitAction::RebaseInteractive {
                onto,
                plan,
                branches,
                autostash: false,
            },
            cx,
        );
    }

    /// Runs the last rebase again, the changed files put aside meanwhile; else the pull.
    pub fn retry_stashed(&mut self, cx: &mut Context<Self>) {
        match self.last_rebase.take() {
            Some(GitAction::Rebase { onto, .. }) => self.run_action(
                GitAction::Rebase {
                    onto,
                    autostash: true,
                },
                cx,
            ),
            Some(GitAction::RebaseInteractive {
                onto,
                plan,
                branches,
                ..
            }) => self.run_action(
                GitAction::RebaseInteractive {
                    onto,
                    plan,
                    branches,
                    autostash: true,
                },
                cx,
            ),
            _ => self.pull_stashed(cx),
        }
    }

    /// Commits a rebase replays: those of its plan, or all of the branch's own.
    fn replayed(&self, action: &GitAction) -> Vec<CommitId> {
        match action {
            GitAction::RebaseInteractive { plan, .. } => {
                plan.steps.iter().map(|s| s.commit.clone()).collect()
            }
            GitAction::Rebase { onto, .. } => self
                .snapshot()
                .and_then(|s| Some(s.only_in(s.head.target()?, onto)))
                .map(|own| own.ids().collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// When `action` takes the branch back before a rebase: whether a force push is needed then.
    fn goes_back(&self, action: &GitAction) -> Option<bool> {
        let (GitAction::RebaseInteractive { onto: to, .. } | GitAction::ResetBranch { to, .. }) =
            action
        else {
            return None;
        };
        let (place, needs_force) = self.goes_back.as_ref()?;
        (place == to).then_some(*needs_force)
    }

    /// Whether the rebase rewrites commits a remote already has.
    pub(super) fn rewrites_pushed(&self, action: &GitAction) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        let goes_back = self.goes_back(action) == Some(true);
        let mut replayed = self.replayed(action).into_iter();
        goes_back || replayed.any(|id| snapshot.is_pushed(&id))
    }

    /// What is said once a rebase has run: how many commits came out of how many.
    pub(super) fn rebase_message(&self, action: &GitAction) -> Option<(String, String)> {
        if self.goes_back(action).is_some() {
            let title = t!("before_rebase.done", branch = self.head_name());
            let text = match action {
                GitAction::RebaseInteractive { plan, .. } => match plan.steps.len() {
                    1 => t!("before_rebase.taken.one"),
                    count => t!("before_rebase.taken.other", count = count),
                },
                _ => t!("before_rebase.taken_none"),
            };
            return Some((title.into_owned(), text.into_owned()));
        }
        let (before, after) = match action {
            GitAction::RebaseInteractive { onto, plan, .. } => {
                if let Some(message) = moved_message(plan).filter(|_| *onto == plan.base) {
                    return Some(message);
                }
                let summary = plan.summary();
                (summary.before, summary.after)
            }
            GitAction::Rebase { .. } => {
                let count = self.replayed(action).len();
                (count, count)
            }
            _ => return None,
        };
        let name = self.head_name();
        let text = t!(
            "rebase.done_text",
            before = before,
            after = after,
            name = name
        );
        Some((t!("rebase.done").into_owned(), text.into_owned()))
    }

    /// Whether a success of `action` ends a rebase.
    pub(super) fn rebase_ended(&self, action: &GitAction) -> bool {
        matches!(
            action,
            GitAction::Rebase { .. }
                | GitAction::RebaseInteractive { .. }
                | GitAction::Continue(OperationKind::Rebase)
                | GitAction::SkipCommit(OperationKind::Rebase)
        )
    }

    /// Other local branches on the commits of the plan, with their commit.
    pub fn branches_on_plan(&self) -> Vec<(String, CommitId)> {
        let plan = self.center.plan().map(|open| &open.plan);
        plan.map_or_else(Vec::new, |plan| self.branches_replayed(plan))
    }

    /// Commits of the plan that the followed branch already has.
    fn pushed_count(&self) -> usize {
        let (Some(open), Some(state)) = (self.center.plan(), self.head_state()) else {
            return 0;
        };
        match state.on_remote {
            true => open.plan.steps.len().saturating_sub(state.ahead),
            false => 0,
        }
    }

    pub fn toggle_move_branches(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.center.plan_mut() {
            open.move_branches = !open.move_branches;
            cx.notify();
        }
    }

    /// Entries of a branch's menu that replay the current branch on it.
    pub fn rebase_onto_entries(&self, git_ref: &fluxio_core::GitRef) -> Vec<PickEntry> {
        let head = self.head_name();
        let name = git_ref.name.clone();
        let current = self.snapshot().and_then(|s| s.head.target());
        let reason = current.and_then(|id| self.onto_reason((id, &head), &git_ref.target, &name));
        let is_detached = self
            .snapshot()
            .is_some_and(|s| matches!(s.head, Head::Detached { .. }));
        let detached = is_detached.then(|| t!("rebase.detached").into_owned());
        let reason = reason.or(detached);
        let entry = |label: String, interactive| PickEntry {
            label,
            reason: reason.clone(),
            pick: Pick::RebaseOnto {
                onto: git_ref.target.clone(),
                name: name.clone(),
                interactive,
            },
        };
        vec![
            entry(
                t!("rebase.onto_menu", head = head, name = name).into_owned(),
                false,
            ),
            entry(
                t!("rebase.onto_interactive_menu", head = head, name = name).into_owned(),
                true,
            ),
        ]
    }

    /// The commit the branch on `head` left `tip` from: the newest of its own that `tip` has.
    fn fork_point(&self, head: &CommitId, tip: &CommitId) -> Option<CommitId> {
        let snapshot = self.snapshot()?;
        let own = snapshot.only_in(head, tip);
        let history = snapshot.all_commits().history();
        let mut row = history.row_of(head)?;
        while own.rows().binary_search(&row).is_ok() {
            row = history.first_parent(row)?;
        }
        Some(history.id(row))
    }

    /// Why the branch `moved`, given by its commit and its name, cannot be replayed on `tip`.
    pub(super) fn onto_reason(
        &self,
        moved: (&CommitId, &str),
        tip: &CommitId,
        name: &str,
    ) -> Option<String> {
        let snapshot = self.snapshot()?;
        let (head, moved) = moved;
        if snapshot.is_partial() {
            return self.reading_reason();
        }
        if snapshot.only_in(tip, head).is_empty() {
            let text = t!("rebase.already_on", head = moved, name = name);
            return Some(text.into_owned());
        }
        if snapshot.operation.is_some() {
            return Some(t!("pick.busy").into_owned());
        }
        match self.fork_point(head, tip) {
            Some(base) => self.replay_reason(head, moved, &base),
            None => Some(t!("rebase.no_common").into_owned()),
        }
    }

    /// Replays the current branch on `onto`: after a question, or through a plan.
    pub fn rebase_onto(
        &mut self,
        onto: CommitId,
        name: String,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.snapshot().and_then(|s| s.head.target());
        let Some(base) = head.and_then(|head| self.fork_point(head, &onto)) else {
            return;
        };
        if interactive {
            self.open_plan_onto(base, onto, Some(name), window, cx);
            return;
        }
        let head = self.head_name();
        let count = self
            .snapshot()
            .and_then(|s| Some(s.only_in(s.head.target()?, &onto).len()))
            .unwrap_or(0);
        let confirm = super::branch_actions::Confirm {
            warning: None,
            title: t!("rebase.onto_title", head = head, name = name).into_owned(),
            text: t!("rebase.onto_text", count = count, name = name).into_owned(),
            button: t!("rebase.onto_confirm").into_owned(),
            lines: Vec::new(),
            actions: vec![GitAction::Rebase {
                onto,
                autostash: false,
            }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }

    fn on_plan_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.center.plan() else {
            return;
        };
        // Keys typed in a message box are its own.
        if !open.focus.is_focused(window) {
            return;
        }
        let (selected, last) = (open.selected, open.plan.steps.len().saturating_sub(1));
        let keys = &event.keystroke;
        let (alt, plain) = (keys.modifiers.alt, !keys.modifiers.modified());
        match keys.key.as_str() {
            "up" if alt => self.move_step(selected, selected.saturating_sub(1), cx),
            "down" if alt => self.move_step(selected, (selected + 1).min(last), cx),
            "up" if plain => self.select_step(selected.saturating_sub(1), cx),
            "down" if plain => self.select_step(selected + 1, cx),
            "enter" if plain => self.start_rebase(cx),
            key if plain => {
                let action = key.chars().next().and_then(RebaseAction::from_key);
                if let Some(action) = action.filter(|a| OFFERED.contains(a)) {
                    self.set_step_action(selected, action, cx);
                }
            }
            _ => {}
        }
    }
}

/// Rows whose group gets a message written in the plan: the reworded ones and the squashed groups.
fn message_roots(plan: &RebasePlan) -> Vec<usize> {
    (0..plan.steps.len())
        .filter(|&index| plan.group_root(index) == Some(index))
        .filter(|&root| plan.steps[root].action == RebaseAction::Reword || plan.has_squash(root))
        .collect()
}

impl RepoView {
    /// Gives each group its message box, and the plan what is typed in them.
    fn sync_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.center.plan_mut() else {
            return;
        };
        let roots = message_roots(&open.plan);
        let ids: Vec<CommitId> = roots
            .iter()
            .map(|&r| open.plan.steps[r].commit.clone())
            .collect();
        open.editors.retain(|id, _| ids.contains(id));
        for (root, id) in roots.into_iter().zip(ids) {
            let mut default = open.plan.steps[root].message.trim_end().to_owned();
            if open.plan.has_squash(root) {
                let mut fresh = open.plan.clone();
                fresh.steps[root].new_message = None;
                default = fresh.group_message(root);
            }
            let (editor, given) = open.editors.entry(id).or_insert_with(|| {
                let editor = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(2, 8)
                        .default_value(default.clone())
                });
                (editor, default.clone())
            });
            // Untouched: it follows the commits joined to the group.
            if editor.read(cx).value().as_ref() == given.as_str() && *given != default {
                editor.update(cx, |editor, cx| {
                    editor.set_value(default.clone(), window, cx)
                });
                *given = default;
            }
            let text = editor.read(cx).value().to_string();
            if open.plan.steps[root].new_message.as_deref() != Some(text.as_str()) {
                open.plan.set_message(root, text);
            }
        }
    }
}

fn counted(count: usize, one: &str, other: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(t!(one, count = count).into_owned()),
        _ => Some(t!(other, count = count).into_owned()),
    }
}

/// What the plan does, in a line.
fn summary_text(plan: &RebasePlan) -> String {
    let summary = plan.summary();
    let mut parts = vec![
        t!(
            "rebase.count",
            before = summary.before,
            after = summary.after
        )
        .into_owned(),
    ];
    parts.extend(counted(
        summary.squashed,
        "rebase.squashed.one",
        "rebase.squashed.other",
    ));
    parts.extend(counted(
        summary.dropped,
        "rebase.dropped.one",
        "rebase.dropped.other",
    ));
    parts.extend(counted(
        summary.reworded,
        "rebase.reworded.one",
        "rebase.reworded.other",
    ));
    parts.extend(counted(
        summary.stops,
        "rebase.stops.one",
        "rebase.stops.other",
    ));
    parts.join(" · ")
}

fn action_color(action: RebaseAction, cx: &Context<RepoView>) -> gpui_kit::Hsla {
    let theme = cx.theme();
    match action {
        RebaseAction::Pick => theme.foreground,
        RebaseAction::Edit => theme.warning,
        RebaseAction::Drop => theme.danger,
        RebaseAction::Reword | RebaseAction::Squash | RebaseAction::Fixup => theme.info,
    }
}

pub(super) fn render(
    view: &mut RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    view.sync_messages(window, cx);
    let view = &*view;
    let Some(open) = view.center.plan() else {
        return div().into_any_element();
    };
    let plan = &open.plan;
    let theme = cx.theme();
    let (border, muted, selected_bg, hover) = (
        theme.border,
        theme.muted_foreground,
        selection(cx),
        theme.list_hover,
    );
    let drop_border = theme.drag_border;
    let head = view.head_name();
    let usable = !view.is_acting() && open.can_start();
    let cancel = button(
        "plan-cancel",
        t!("rebase.cancel"),
        Look::Plain,
        cx,
        |view, _, cx| view.close_plan(cx),
    );
    let start = button(
        "plan-start",
        t!("rebase.start"),
        if usable { Look::Main } else { Look::Off },
        cx,
        |view, _, cx| view.start_rebase(cx),
    );
    let title = match &open.onto_name {
        Some(name) => t!("rebase.title_onto", head = head, name = name).into_owned(),
        None => t!("rebase.title", head = head).into_owned(),
    };
    let pushed = view.pushed_count();
    let upstream = view
        .head_state()
        .and_then(|s| s.tracking.upstream.as_ref())
        .map(|u| u.name.clone())
        .unwrap_or_default();
    let pushed = (pushed > 0).then(|| {
        let text = t!("rebase.pushed", count = pushed, upstream = upstream).into_owned();
        div()
            .id("plan-pushed")
            .test_support()
            .aria_label(text.clone())
            .child(text)
    });
    let branches = view.branches_on_plan();
    let moving = (!branches.is_empty()).then(|| {
        let names: Vec<&str> = branches.iter().map(|(name, _)| name.as_str()).collect();
        let mark = Mark::tick(open.move_branches);
        let text = t!("rebase.move_branches", names = names.join(", ")).into_owned();
        div()
            .id("plan-move-branches")
            .test_support()
            .aria_label(format!("{mark} {text}"))
            .flex()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(|view, _, _, cx| view.toggle_move_branches(cx)))
            .child(mark)
            .child(text)
    });
    let warning = cx.theme().warning;
    let warnings = (pushed.is_some() || moving.is_some()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .rounded(zoomed(skin(cx).row_radius))
            .bg(warning.opacity(0.12))
            .text_xs()
            .children(pushed)
            .children(moving)
    });
    let subtitle = t!(
        "rebase.subtitle",
        sha = plan.base.short(),
        up = written("alt-up", cx),
        down = written("alt-down", cx)
    )
    .into_owned();
    let entity = cx.entity().downgrade();
    let after = rebase_forecast::after(open, view.zoom(), cx);
    let is_tight = after.is_some();
    let roots = message_roots(plan);
    let group_color = cx.theme().info;
    let danger = cx.theme().danger;
    let rows = plan.steps.iter().enumerate().flat_map(|(index, step)| {
        let root = plan.group_root(index);
        let grouped = match root {
            Some(root) if root != index => true,
            Some(root) => {
                (0..root).any(|i| plan.steps[i].action.joins() && plan.group_root(i) == Some(root))
            }
            None => false,
        };
        let alone = step.action.joins() && root.is_none();
        let author = view
            .commit_by_id(&step.commit)
            .map(|c| c.author.name.clone())
            .unwrap_or_default();
        let word = step.action.word();
        let spoken = format!("{word} {} {}", step.commit.short(), step.summary);
        let dropped = step.action == RebaseAction::Drop;
        let entity = entity.clone();
        let menu = Button::new(("plan-action", index))
            .label(word)
            .ghost()
            .xsmall()
            .text_color(action_color(step.action, cx))
            .dropdown_menu(move |menu, _, _| {
                OFFERED.into_iter().fold(menu, |menu, action| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(action.word()).checked(false).on_click(
                        move |_, _, cx| {
                            let _ = entity
                                .update(cx, |view, cx| view.set_step_action(index, action, cx));
                        },
                    ))
                })
            });
        let stop = (step.action == RebaseAction::Edit).then(|| {
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().warning)
                .child(t!("rebase.stop_here"))
        });
        let alone = alone.then(|| {
            div()
                .id(("plan-alone", index))
                .test_support()
                .aria_label(t!("rebase.nothing_under").into_owned())
                .flex_none()
                .text_xs()
                .text_color(danger)
                .child(t!("rebase.nothing_under"))
        });
        let moved = match step.action.joins() {
            true => plan.moved_down(index),
            false => 0,
        };
        let moved =
            counted(moved, "rebase.moved_down.one", "rebase.moved_down.other").map(|text| {
                div()
                    .id(("plan-moved", index))
                    .test_support()
                    .aria_label(text.clone())
                    .flex_none()
                    .text_xs()
                    .text_color(muted)
                    .child(text)
            });
        // The first is what matters most: without room for all, it is the one that stays.
        let mark = open.forecast.mark(index, plan, cx);
        let notes = [
            alone.map(IntoElement::into_any_element),
            mark,
            stop.map(IntoElement::into_any_element),
            moved.map(IntoElement::into_any_element),
        ];
        let notes = notes.into_iter().flatten();
        let notes = notes.take(if is_tight { 1 } else { usize::MAX });
        let muted = muted_on(index == open.selected, cx);
        let message = roots.contains(&index).then(|| {
            let editor = open
                .editors
                .get(&step.commit)
                .map(|(editor, _)| editor.clone());
            let label = if plan.has_squash(index) {
                t!("rebase.squash_message")
            } else {
                t!("rebase.new_message")
            };
            div()
                .id(("plan-message", index))
                .flex()
                .flex_col()
                .gap_1()
                .pl_8()
                .pr_3()
                .py_2()
                .border_b_1()
                .border_color(border)
                .border_l_2()
                .text_xs()
                .child(div().text_color(group_color).child(label.clone()))
                .children(editor.map(|editor| Textarea::new(&editor).aria_label(label)))
                .into_any_element()
        });
        let dragged = DraggedStep {
            from: index,
            text: step.summary.clone().into(),
        };
        let row = div()
            .id(("plan-row", index))
            .test_support()
            .aria_label(spoken)
            .flex()
            .items_center()
            .gap_3()
            .h_9()
            .px_3()
            .border_b_1()
            .border_color(border)
            .when(grouped, |row| row.border_l_2().border_color(group_color))
            .when(index == open.selected, |row| row.bg(selected_bg))
            .hover(move |row| row.bg(hover))
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| view.select_step(index, cx)))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<DraggedStep>(move |row, _, _, _| {
                row.border_t_2().border_color(drop_border)
            })
            .on_drop(cx.listener(move |view, dragged: &DraggedStep, _, cx| {
                view.move_step(dragged.from, index, cx)
            }))
            .child(div().flex_none().text_color(muted).child("⋮⋮"))
            .child(div().flex_none().w_20().child(menu))
            .child(
                div()
                    .flex_none()
                    .w_16()
                    .font_family(code_font(cx))
                    .text_color(muted)
                    .child(step.commit.short().to_owned()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(dropped, |text| text.line_through().text_color(muted))
                    .child(step.summary.clone()),
            )
            .children(notes)
            // The detail of the commit has it too.
            .when(!is_tight, |row| {
                row.child(div().flex_none().text_xs().text_color(muted).child(author))
            })
            .into_any_element();
        std::iter::once(row).chain(message)
    });
    let base_row = div()
        .id("plan-base")
        .test_support()
        .flex()
        .items_center()
        .gap_3()
        .h_9()
        .px_3()
        .text_color(muted)
        .child(div().flex_none().w_20().pl_6().child(t!("rebase.base")))
        .child(
            div()
                .flex_none()
                .w_16()
                .font_family(code_font(cx))
                .child(plan.base.short().to_owned()),
        );
    let summary = summary_text(plan);
    div()
        .id("plan")
        .test_support()
        .track_focus(&open.focus)
        .on_key_down(cx.listener(RepoView::on_plan_key))
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .text_sm()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("plan-title")
                                .test_support()
                                .aria_label(title.clone())
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(div().text_xs().text_color(muted).child(subtitle)),
                )
                .child(div().flex().gap_2().text_xs().child(cancel).child(start)),
        )
        .children(warnings)
        .children(open.forecast.banner(plan, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .flex()
                .border_1()
                .border_color(border)
                .rounded(zoomed(skin(cx).row_radius))
                .child(
                    div()
                        .id("plan-rows")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .children(rows)
                        .child(base_row),
                )
                .children(after)
                .child(rebase_forecast::follow_width(open, cx)),
        )
        .child(
            div()
                .flex()
                .text_xs()
                .text_color(muted)
                .child(
                    div()
                        .id("plan-summary")
                        .test_support()
                        .aria_label(summary.clone())
                        .flex_1()
                        .child(summary),
                )
                .child(t!("rebase.order")),
        )
        .into_any_element()
}
