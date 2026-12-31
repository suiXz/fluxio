//! A branch dragged onto another one: nothing runs, a menu says what can be done with the two.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, GitRef, PushTarget, RefKind};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::rehearsal::Forecast;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable, FontWeight, Hsla, Pixels, Point, Render,
    Subscription, Task, TestSupportExt, WeakEntity, Window, anchored, deferred, div, prelude::*,
    px,
};
use rust_i18n::t;

use super::icons;
use super::patch_apply::StopOnDrop;
use super::picking::Pick;
use super::rebase_forecast::files_text;
use super::ref_commands::is_branch;
use super::repo_view::RepoView;
use super::theme::{muted_on, rgb_hex, selection, skin};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::model::skin::LabelStyle;

const DRAGGED_HEIGHT: f32 = 24.0;

/// The colors of the label of a branch.
#[derive(Clone, Copy)]
pub(super) struct LabelColors {
    pub(super) fill: Hsla,
    pub(super) ink: Hsla,
    pub(super) line: Option<Hsla>,
}

impl LabelColors {
    /// Those of the graph, for a branch on a lane of this color.
    pub(super) fn of_lane(lane: Hsla, is_head: bool, cx: &App) -> Self {
        let theme = cx.theme();
        let outlined = skin(cx).labels == LabelStyle::Outlined;
        let on_lane = skin(cx).lane_ink.map(rgb_hex);
        let (fill, ink) = match (is_head, on_lane) {
            // Where every label is colored, the current branch is the one that is not.
            (true, _) if outlined || on_lane.is_some() => (theme.foreground, theme.background),
            (true, _) => (lane, theme.background),
            (false, Some(ink)) => (lane, ink),
            (false, None) => (lane.opacity(skin(cx).label_opacity), theme.foreground),
        };
        let line = match is_head {
            true => theme.foreground,
            false => theme.input,
        };
        Self {
            fill,
            ink,
            line: outlined.then_some(line),
        }
    }
}

/// The branch being moved with the mouse; also what follows the pointer.
#[derive(Clone)]
pub struct DraggedBranch {
    git_ref: GitRef,
    colors: LabelColors,
    /// Where the pointer took it: it stays under the pointer, not over what is aimed at.
    grip: Point<Pixels>,
}

impl Render for DraggedBranch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let LabelColors { fill, ink, line } = self.colors;
        let radius = zoomed(skin(cx).label_radius);
        let place = match self.git_ref.kind {
            RefKind::RemoteBranch { .. } => icons::REMOTE,
            _ => icons::LOCAL,
        };
        let label = div()
            .id("dragged-branch")
            .test_support()
            .aria_label(self.git_ref.name.clone())
            .h(zoomed(DRAGGED_HEIGHT))
            .px(zoomed(10.))
            .flex()
            .items_center()
            .gap_1()
            .rounded(radius)
            .bg(fill)
            .border_1()
            .border_color(line.unwrap_or(theme.drag_border))
            .text_color(ink)
            .text_size(zoomed(13.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(self.git_ref.name.clone())
            .child(Icon::new(place).xsmall());
        // The fill of a label can let what is under it show.
        let backed = div()
            .rounded(radius)
            .bg(theme.background)
            .shadow_lg()
            .child(label);
        div()
            .pl(self.grip.x + px(6.))
            .pt(self.grip.y + px(14.))
            .child(backed)
    }
}

/// What an entry of the menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Does {
    Nothing,
    Merge,
    Rebase {
        interactive: bool,
    },
    Push(PushTarget),
    /// Under another name than its own: asked first.
    PushElsewhere(PushTarget),
    /// Over commits that the branch does not have: asked first, with these commits.
    ForcePush(PushTarget),
}

/// An entry of the menu, and what it would do.
#[derive(Clone, Debug)]
struct Entry {
    label: String,
    note: String,
    /// Grey: its note says why.
    is_off: bool,
    does: Does,
}

/// What is known of what git was asked about.
#[derive(Debug, Default)]
enum Foreseen<T> {
    #[default]
    Looking,
    Told(T),
    /// Git is too old to tell.
    Unknown,
}

/// What is known of the conflicts of what is offered.
#[derive(Debug, Default)]
struct Outlook {
    /// The files in conflict.
    merge: Foreseen<Vec<String>>,
    rebase: Foreseen<Forecast>,
}

/// The menu open where a branch was dropped.
pub(super) struct DropMenu {
    from: GitRef,
    onto: GitRef,
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    outlook: Outlook,
    _closed: Subscription,
    _foresee: Vec<Task<()>>,
    _stop: StopOnDrop,
}

/// What a drag makes of a row or a label.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DragState {
    #[default]
    Unmoved,
    /// The one being dragged.
    Moved,
    /// Can receive the one being dragged.
    Target,
}

/// Lets a row or a label that stands for a branch be dragged, and receive another one.
pub(super) fn draggable<E>(
    row: E,
    git_ref: &GitRef,
    colors: LabelColors,
    drag: DragState,
    view: WeakEntity<RepoView>,
    cx: &App,
) -> E
where
    E: StatefulInteractiveElement + Styled + FluentBuilder,
{
    if !is_branch(git_ref) {
        return row;
    }
    let (aimed, line) = (selection(cx), cx.theme().drag_border);
    // Not a color of the lanes: it stands out around every label.
    let around = cx.theme().warning;
    let (own, onto) = (git_ref.full_name.clone(), git_ref.clone());
    let started = view.clone();
    row.on_drag(
        DraggedBranch {
            git_ref: git_ref.clone(),
            colors,
            grip: Point::default(),
        },
        move |dragged, grip, _, cx: &mut App| {
            let _ = started.update(cx, |view, cx| {
                view.stop_hover(cx);
                view.dragged = Some(dragged.git_ref.full_name.clone());
                cx.notify();
            });
            cx.new(|_| DraggedBranch {
                grip,
                ..dragged.clone()
            })
        },
    )
    .when(drag == DragState::Moved, |row| row.opacity(0.4))
    .when(drag == DragState::Target, |row| {
        row.border_1().border_color(around)
    })
    .can_drop(move |dragged, _, _| {
        let dragged = dragged.downcast_ref::<DraggedBranch>();
        dragged.is_some_and(|dragged| dragged.git_ref.full_name != own)
    })
    .drag_over::<DraggedBranch>(move |row, _, _, _| row.bg(aimed).border_1().border_color(line))
    .on_drop(move |dragged: &DraggedBranch, window, cx| {
        let from = dragged.git_ref.clone();
        let _ = view.update(cx, |view, cx| {
            view.open_drop_menu(from, onto.clone(), window, cx)
        });
    })
}

impl RepoView {
    /// What the drag going on, if any, makes of this ref.
    pub(super) fn drag_state(&self, git_ref: &GitRef, cx: &App) -> DragState {
        match self.dragged.as_ref().filter(|_| cx.has_active_drag()) {
            Some(dragged) if *dragged == git_ref.full_name => DragState::Moved,
            Some(_) if is_branch(git_ref) => DragState::Target,
            _ => DragState::Unmoved,
        }
    }

    /// Whether a branch is being dragged.
    pub(super) fn is_dragging(&self, cx: &App) -> bool {
        self.dragged.is_some() && cx.has_active_drag()
    }

    pub fn has_drop_menu(&self) -> bool {
        self.drop_menu.is_some()
    }

    fn open_drop_menu(
        &mut self,
        from: GitRef,
        onto: GitRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragged = None;
        if self.prompt.is_some() || self.ask.is_some() || self.is_acting() {
            return;
        }
        if self.waits_for_history(cx) {
            return;
        }
        let outlook = Outlook::default();
        let entries = self.drop_entries(&from, &onto, &outlook);
        let view = cx.entity().downgrade();
        let title = title(&from, &onto);
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            fill(
                menu.accessibility_label(title.clone()),
                title,
                entries,
                &view,
            )
        });
        menu.focus_handle(cx).focus(window, cx);
        let closed = cx.subscribe_in(
            &menu,
            window,
            |view, _, _: &gpui_kit::DismissEvent, _, cx| {
                view.drop_menu = None;
                view.refocus = view.prompt.is_none();
                cx.notify();
            },
        );
        let stopped = Arc::<AtomicBool>::default();
        let (ours, theirs) = (onto.target.clone(), from.target.clone());
        let mut foresee = Vec::new();
        if self.may_conflict(&from, &onto) {
            let (into, from) = (ours.clone(), theirs.clone());
            let ask = move |git: Git| git.foresee_merge(&into, &from);
            foresee.push(self.foresee(ask, |known, told| known.merge = told, window, cx));
        }
        if self.may_stop(&from, &onto) {
            let stopped = stopped.clone();
            let ask = move |git: Git| git.foresee_rebase(&ours, &theirs, &stopped).ok();
            foresee.push(self.foresee(ask, |known, told| known.rebase = told, window, cx));
        }
        self.drop_menu = Some(DropMenu {
            from,
            onto,
            at: window.mouse_position(),
            menu,
            outlook,
            _closed: closed,
            _foresee: foresee,
            _stop: StopOnDrop(stopped),
        });
        cx.notify();
    }

    /// Asks git, in the background, what an entry of the menu would leave to resolve.
    fn foresee<T: Send + 'static>(
        &self,
        ask: impl FnOnce(Git) -> Option<T> + Send + 'static,
        keep: fn(&mut Outlook, Foreseen<T>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let root = self.path().to_path_buf();
        let git = ready_git(cx);
        let task = cx.background_spawn(async move {
            let (program, env) = git.await?;
            let program = program.path;
            ask(Git { program, env, root })
        });
        cx.spawn_in(window, async move |this, cx| {
            let foreseen = task.await.map_or(Foreseen::Unknown, Foreseen::Told);
            let _ = this.update_in(cx, |view, window, cx| {
                if let Some(open) = &mut view.drop_menu {
                    keep(&mut open.outlook, foreseen);
                }
                let Some(open) = &view.drop_menu else {
                    return;
                };
                let entries = view.drop_entries(&open.from, &open.onto, &open.outlook);
                let title = title(&open.from, &open.onto);
                let (menu, view) = (open.menu.clone(), cx.entity().downgrade());
                menu.update(cx, |menu, cx| {
                    menu.rebuild(window, cx, |menu, _, _| fill(menu, title, entries, &view));
                });
            });
        })
    }

    pub(super) fn render_drop_menu(&self) -> Option<AnyElement> {
        let open = self.drop_menu.as_ref()?;
        let menu = anchored()
            .position(open.at)
            .snap_to_window_with_margin(px(8.))
            .child(open.menu.clone());
        Some(deferred(menu).with_priority(1).into_any_element())
    }

    fn drop_entries(&self, from: &GitRef, onto: &GitRef, outlook: &Outlook) -> Vec<Entry> {
        let on_server = |r: &GitRef| matches!(r.kind, RefKind::RemoteBranch { .. });
        match (on_server(from), on_server(onto)) {
            (true, true) => vec![Entry {
                label: t!("drop.nothing").into_owned(),
                note: t!("drop.nothing_note").into_owned(),
                is_off: true,
                does: Does::Nothing,
            }],
            (true, false) => vec![self.merge_drop(from, onto, &outlook.merge)],
            (false, true) => {
                let push = self.push_drop(from, onto);
                let rebase = self.rebase_drop(from, onto, Some(&outlook.rebase));
                push.into_iter().chain([rebase]).collect()
            }
            (false, false) => vec![
                self.merge_drop(from, onto, &outlook.merge),
                self.rebase_drop(from, onto, Some(&outlook.rebase)),
                self.rebase_drop(from, onto, None),
            ],
        }
    }

    fn is_busy(&self) -> Option<String> {
        let busy = self.snapshot()?.operation.is_some();
        busy.then(|| t!("pick.busy").into_owned())
    }

    /// Why this branch cannot be checked out, when it is not already.
    fn checkout_reason(&self, git_ref: &GitRef) -> Option<String> {
        let elsewhere = !self.is_current_ref(git_ref) && self.busy_worktree(git_ref).is_some();
        elsewhere.then(|| t!("drop.elsewhere", name = git_ref.name).into_owned())
    }

    /// What a note begins with when another branch has to be checked out first.
    fn checkout_first(&self, git_ref: &GitRef) -> String {
        match self.is_current_ref(git_ref) {
            true => String::new(),
            false => format!("{} ", t!("drop.checkout_first", name = git_ref.name)),
        }
    }

    pub(super) fn count_only_in(&self, theirs: &CommitId, ours: &CommitId) -> usize {
        self.snapshot().map_or(0, |s| s.only_in(theirs, ours).len())
    }

    /// Whether the menu offers a merge that is not a mere fast-forward.
    fn may_conflict(&self, from: &GitRef, onto: &GitRef) -> bool {
        onto.kind == RefKind::LocalBranch
            && self.count_only_in(&from.target, &onto.target) > 0
            && self.count_only_in(&onto.target, &from.target) > 0
    }

    /// Whether the menu offers a rebase that has commits to replay.
    fn may_stop(&self, from: &GitRef, onto: &GitRef) -> bool {
        from.kind == RefKind::LocalBranch
            && self.rebase_reason_there(from, onto).is_none()
            && self.count_only_in(&from.target, &onto.target) > 0
    }

    fn rebase_reason_there(&self, from: &GitRef, onto: &GitRef) -> Option<String> {
        self.onto_reason((&from.target, &from.name), &onto.target, &onto.name)
            .or_else(|| self.checkout_reason(from))
    }

    fn merge_drop(&self, from: &GitRef, onto: &GitRef, foreseen: &Foreseen<Vec<String>>) -> Entry {
        let has_all = self.count_only_in(&from.target, &onto.target) == 0;
        let has_all = has_all.then(|| t!("drop.has_all", name = onto.name).into_owned());
        let busy = || self.is_busy().or_else(|| self.checkout_reason(onto));
        let reason = has_all.or_else(busy);
        let outcome = || match foreseen {
            _ if !self.may_conflict(from, onto) => t!("drop.fast_forward"),
            Foreseen::Looking => t!("drop.looking"),
            Foreseen::Unknown => t!("drop.unknown"),
            Foreseen::Told(files) => match files.as_slice() {
                [] => t!("drop.clean"),
                [file] => t!("drop.conflict.one", file = file),
                files => t!("drop.conflict.other", count = files.len()),
            },
        };
        Entry {
            label: t!("merge.menu", name = from.name, head = onto.name).into_owned(),
            is_off: reason.is_some(),
            note: reason.unwrap_or_else(|| self.checkout_first(onto) + &outcome()),
            does: Does::Merge,
        }
    }

    /// The rebase, with what is known of its conflicts; without, the one that opens the plan.
    fn rebase_drop(
        &self,
        from: &GitRef,
        onto: &GitRef,
        foreseen: Option<&Foreseen<Forecast>>,
    ) -> Entry {
        let interactive = foreseen.is_none();
        let reason = self.rebase_reason_there(from, onto);
        let (head, name) = (&from.name, &onto.name);
        let label = match interactive {
            true => t!("rebase.onto_interactive_menu", head = head, name = name),
            false => t!("rebase.onto_menu", head = head, name = name),
        };
        let note = || {
            let outcome = match foreseen {
                None => t!("drop.plan").into_owned(),
                Some(foreseen) if self.may_stop(from, onto) => {
                    self.replay_note(from, onto) + &stop_note(foreseen)
                }
                Some(_) => self.replay_note(from, onto),
            };
            self.checkout_first(from) + &outcome
        };
        Entry {
            label: label.into_owned(),
            is_off: reason.is_some(),
            note: reason.unwrap_or_else(note),
            does: Does::Rebase { interactive },
        }
    }

    /// How many commits a rebase moves, or how many of them its remote branch already has.
    fn replay_note(&self, from: &GitRef, onto: &GitRef) -> String {
        if let Some((name, tip)) = self.followed_tip(&from.name)
            && let Some(snapshot) = self.snapshot()
        {
            let sent = snapshot.history_of(&tip);
            let own = snapshot.only_in(&from.target, &onto.target);
            let count = own.ids().filter(|id| sent.contains(id)).count();
            match count {
                0 => {}
                1 => return t!("drop.force.one", count = 1, name = name).into_owned(),
                count => return t!("drop.force.other", count = count, name = name).into_owned(),
            }
        }
        match self.count_only_in(&from.target, &onto.target) {
            1 => t!("drop.follows.one", count = 1, name = onto.name).into_owned(),
            count => t!("drop.follows.other", count = count, name = onto.name).into_owned(),
        }
    }

    /// The remote branch that a local one follows, and its commit.
    fn followed_tip(&self, branch: &str) -> Option<(String, CommitId)> {
        let snapshot = self.snapshot()?;
        let followed = snapshot.branch_state(branch)?.tracking.upstream.as_ref()?;
        let mut refs = snapshot.refs.iter();
        let found = refs
            .find(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && r.name == followed.name)?;
        Some((found.name.clone(), found.target.clone()))
    }

    fn push_drop(&self, from: &GitRef, onto: &GitRef) -> Option<Entry> {
        let RefKind::RemoteBranch { remote } = &onto.kind else {
            return None;
        };
        let branch = onto.name.strip_prefix(remote.as_str())?.strip_prefix('/')?;
        let followed = self.snapshot()?.branch_state(&from.name);
        let followed = followed.and_then(|state| state.tracking.upstream.as_ref());
        let target = PushTarget {
            remote: remote.clone(),
            branch: branch.to_owned(),
            follow: followed.is_none(),
        };
        let is_own = branch == from.name || followed.is_some_and(|f| f.name == onto.name);
        let ahead = self.count_only_in(&from.target, &onto.target);
        let behind = self.count_only_in(&onto.target, &from.target);
        let (note, does) = match (ahead, behind) {
            (0, 0) => (t!("drop.is_there"), Does::Nothing),
            (0, _) => (t!("drop.is_older", name = onto.name), Does::Nothing),
            (_, 1..) => (
                t!("drop.refused", name = onto.name),
                Does::ForcePush(target),
            ),
            (ahead, 0) => {
                let note = match ahead {
                    1 => t!("drop.sends.one", count = 1),
                    _ => t!("drop.sends.other", count = ahead),
                };
                let does = match is_own {
                    true => Does::Push(target),
                    false => Does::PushElsewhere(target),
                };
                (note, does)
            }
        };
        let label = match does {
            Does::PushElsewhere(_) | Does::ForcePush(_) => {
                t!("drop.push_ask", name = from.name, onto = onto.name)
            }
            _ => t!("drop.push", name = from.name, onto = onto.name),
        };
        Some(Entry {
            label: label.into_owned(),
            note: note.into_owned(),
            is_off: does == Does::Nothing,
            does,
        })
    }

    fn run_drop(&mut self, does: &Does, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.drop_menu.take() else {
            return;
        };
        let (from, onto) = (open.from, open.onto);
        match does {
            Does::Nothing => {}
            Does::Merge => {
                let pick = Pick::Merge {
                    commit: from.target,
                    name: Some(from.name),
                };
                self.pick_on(&onto, pick, window, cx);
            }
            Does::Rebase { interactive } => {
                let pick = Pick::RebaseOnto {
                    onto: onto.target,
                    name: onto.name,
                    interactive: *interactive,
                };
                self.pick_on(&from, pick, window, cx);
            }
            Does::Push(target) => {
                let push = GitAction::Push {
                    branch: from.name,
                    target: target.clone(),
                };
                self.run_action(push, cx);
            }
            Does::PushElsewhere(target) => {
                self.ask_push_there(&from.name, target.clone(), window, cx)
            }
            Does::ForcePush(target) => {
                self.ask_force_push_to(from.name, target.clone(), window, cx)
            }
        }
    }
}

/// What follows the note of a rebase: where it would stop.
fn stop_note(foreseen: &Foreseen<Forecast>) -> String {
    let said = match foreseen {
        Foreseen::Looking => t!("drop.looking"),
        Foreseen::Unknown => return String::new(),
        Foreseen::Told(forecast) => match &forecast.stop {
            Some(stop) => t!(
                "drop.stops",
                at = stop.at + 1,
                total = forecast.total,
                files = files_text(&stop.files)
            ),
            None if forecast.checked < forecast.total => {
                t!("rebase.checked_up_to", count = forecast.checked)
            }
            None => t!("drop.clean"),
        },
    };
    format!(" {said}")
}

fn title(from: &GitRef, onto: &GitRef) -> String {
    format!("{} → {}", from.name, onto.name)
}

fn fill(
    menu: PopupMenu,
    title: String,
    entries: Vec<Entry>,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    let menu = entries.into_iter().fold(menu.label(title), |menu, entry| {
        let (view, does) = (view.clone(), entry.does.clone());
        let spoken = format!("{} — {}", entry.label, entry.note);
        let item = PopupMenuItem::element(move |_, cx| {
            let quiet = muted_on(false, cx);
            div()
                .py_1()
                .flex()
                .flex_col()
                .child(entry.label.clone())
                .child(div().text_xs().text_color(quiet).child(entry.note.clone()))
        });
        let item = item.accessibility_label(spoken).disabled(entry.is_off);
        menu.item(item.on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| view.run_drop(&does, window, cx));
        }))
    });
    menu.separator()
        .item(PopupMenuItem::new(t!("branch.cancel")).on_click(|_, _, _| {}))
}
