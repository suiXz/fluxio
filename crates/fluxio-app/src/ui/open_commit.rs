//! Going on any commit: on a branch that is there, on a new one, or on none, and the way back.

use fluxio_core::{CommitId, GitRef, Head, RefKind};
use fluxio_git::actions::GitAction;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, FontWeight, SharedString, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, button, listed};
use super::delete_branch::name_there;
use super::picking::{Pick, PickEntry};
use super::repo_view::RepoView;
use super::{icons, shell, zoomed};

/// A commit to go on, and the branches that are there.
#[derive(Clone)]
pub(super) struct Landing {
    pub(super) at: CommitId,
    summary: String,
    /// The local ones first; the current one is left out.
    pub(super) branches: Vec<GitRef>,
}

impl RepoView {
    /// Asks how to go on a commit; nothing moves before the answer.
    pub fn ask_checkout(&mut self, at: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let summary = self.commit_of(&at).map(|c| c.summary.clone());
        let landing = Landing {
            summary: summary.unwrap_or_default(),
            branches: self.branches_on(&at),
            at,
        };
        self.ask_landing(landing, window, cx);
    }

    /// The entry of the commit menu, above the one that moves the current branch there.
    pub(super) fn checkout_entry(&self, id: &CommitId) -> PickEntry {
        let on_it = self.is_on(id);
        let on_it = on_it.then(|| t!("commit.checkout.on_it").into_owned());
        PickEntry {
            label: t!("commit.checkout.menu").into_owned(),
            reason: self.busy_reason().or(on_it),
            pick: Pick::Checkout(id.clone()),
        }
    }

    fn is_on(&self, id: &CommitId) -> bool {
        self.snapshot().and_then(|s| s.head.target()) == Some(id)
    }

    /// The branches to go on at this commit: a remote one only when no local one stands for it.
    fn branches_on(&self, id: &CommitId) -> Vec<GitRef> {
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        let on_it = || refs.iter().filter(|r| &r.target == id);
        let local = on_it().filter(|r| r.kind == RefKind::LocalBranch);
        let is_here = |name: &str| local.clone().any(|r| r.name == name);
        let remote = on_it().filter(|r| match name_there(r) {
            Some((_, name)) => name != "HEAD" && !is_here(name),
            None => false,
        });
        let others = local.clone().filter(|r| !self.is_current_ref(r));
        others.chain(remote).cloned().collect()
    }

    /// Leaves the question for a branch that is on the commit.
    pub(super) fn land_on(&mut self, branch: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() || self.operation().is_some() {
            return;
        }
        self.close_prompt(cx);
        self.focus_center(window, cx);
        self.open_branch(branch, window, cx);
    }

    fn look_at(&mut self, at: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        self.close_prompt(cx);
        self.focus_center(window, cx);
        let tag = at.short().to_owned();
        self.run_action(GitAction::Detach { tag, at }, cx);
    }

    /// The branch left for a commit, while HEAD is on none.
    fn way_back(&self) -> Option<GitRef> {
        let snapshot = self.snapshot()?;
        let name = snapshot.last_branch()?;
        let mut refs = snapshot.refs.iter();
        let branch = refs.find(|r| r.kind == RefKind::LocalBranch && r.name == name)?;
        self.busy_worktree(branch).is_none().then(|| branch.clone())
    }

    /// Goes back to the branch left for a commit; asks first when commits would stay on no branch.
    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(branch) = self.way_back().filter(|_| !self.is_acting()) else {
            return;
        };
        let alone = self.snapshot().map_or(Vec::new(), |s| s.on_no_branch());
        let text = match alone.len() {
            0 => return self.switch_to(&branch, cx),
            1 => t!("commit.checkout.back_one"),
            count => t!("commit.checkout.back_other", count = count),
        };
        let name = &branch.name;
        let confirm = Confirm {
            title: t!("commit.checkout.back_title", name = name).into_owned(),
            text: text.into_owned(),
            warning: None,
            button: t!("commit.checkout.back", name = name).into_owned(),
            lines: listed(&alone),
            actions: vec![GitAction::Switch {
                branch: name.clone(),
            }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }
}

/// The commit, and what each answer gives.
pub(super) fn landing_text(
    view: &RepoView,
    landing: &Landing,
    cx: &Context<RepoView>,
) -> impl IntoElement + use<> {
    let text = match landing.branches.is_empty() {
        _ if view.operation().is_some() => t!("commit.checkout.busy"),
        _ if view.is_on(&landing.at) => t!("commit.checkout.here"),
        true => t!("commit.checkout.text"),
        false => t!("commit.checkout.text_branch"),
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id("landing-commit")
                .test_support()
                .aria_label(landing.summary.clone())
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(landing.summary.clone()),
        )
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone().into_owned())
                .child(text.into_owned()),
        )
}

/// A button for each branch on the commit; the first is the main answer until a name is typed.
pub(super) fn landing_branches(
    view: &RepoView,
    landing: &Landing,
    has_name: bool,
    cx: &Context<RepoView>,
) -> Option<impl IntoElement + use<>> {
    let is_busy = view.operation().is_some();
    let branches = landing.branches.iter().enumerate().map(|(index, branch)| {
        let look = match index {
            _ if is_busy => Look::Off,
            0 if !has_name => Look::Main,
            _ => Look::Plain,
        };
        let (text, branch) = (
            t!("branch.twin.checkout", name = branch.name),
            branch.clone(),
        );
        button(
            ("landing-branch", index),
            text,
            look,
            cx,
            move |view: &mut RepoView, window, cx| view.land_on(&branch, window, cx),
        )
    });
    let branches: Vec<AnyElement> = branches.collect();
    (!branches.is_empty()).then(|| {
        div()
            .id("landing-branches")
            .max_h(zoomed(180.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(branches)
    })
}

/// Goes on the commit without any branch; nothing when HEAD is there already.
pub(super) fn look_button(
    view: &RepoView,
    landing: &Landing,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let look = match view.operation() {
        Some(_) => Look::Off,
        None => Look::Plain,
    };
    let at = landing.at.clone();
    (!view.is_on(&landing.at)).then(|| {
        button(
            "landing-look",
            t!("commit.checkout.look"),
            look,
            cx,
            move |view: &mut RepoView, window, cx| view.look_at(at.clone(), window, cx),
        )
    })
}

/// Says in the toolbar that HEAD is on no branch, with the way back to the one before.
pub(super) fn no_branch(view: &RepoView, cx: &Context<RepoView>) -> Vec<AnyElement> {
    let is_detached = view
        .snapshot()
        .is_some_and(|s| matches!(s.head, Head::Detached { .. }));
    // A rebase leaves the branch for a while: its banner says so.
    if !is_detached || view.operation().is_some() {
        return Vec::new();
    }
    let text = SharedString::from(t!("commit.checkout.none").into_owned());
    let said = div()
        .id("toolbar-no-branch")
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .font_weight(FontWeight::MEDIUM)
        .child(text)
        .into_any_element();
    let back = view.way_back().map(|branch| {
        let text = SharedString::from(t!("commit.checkout.back", name = branch.name).into_owned());
        let hover = cx.theme().list_hover;
        div()
            .id("toolbar-back")
            .test_support()
            .aria_label(text.clone())
            .self_center()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .rounded_full()
            .border_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .hover(move |pill| pill.bg(hover))
            .on_click(cx.listener(|view, _, window, cx| view.go_back(window, cx)))
            .text_xs()
            .child(
                Icon::new(icons::BRANCH)
                    .xsmall()
                    .text_color(shell::header(cx).quiet),
            )
            .child(div().min_w_0().truncate().child(text))
            .into_any_element()
    });
    [said].into_iter().chain(back).collect()
}
