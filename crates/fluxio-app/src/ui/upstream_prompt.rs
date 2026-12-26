//! The remote branch a local one follows, and the window that changes it.

use fluxio_core::{GitRef, RefKind};
use fluxio_git::actions::GitAction;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    App, Context, ElementId, Entity, Subscription, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::icons;
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::i18n::edit_menu;

/// Asks which remote branch a local one follows.
pub struct UpstreamPrompt {
    branch: String,
    /// The full name of the chosen branch: none follows nothing.
    chosen: Option<String>,
    filter: Entity<InputState>,
    _events: Subscription,
}

impl UpstreamPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.filter.update(cx, |input, cx| input.focus(window, cx));
    }
}

impl RepoView {
    /// The branches of the remotes, as last seen here.
    fn remote_branches(&self) -> impl Iterator<Item = &GitRef> {
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        refs.iter().filter(|r| {
            matches!(r.kind, RefKind::RemoteBranch { .. }) && !r.name.ends_with("/HEAD")
        })
    }

    /// The remote branch that `branch` follows, even one that is gone.
    pub(super) fn followed_name(&self, branch: &str) -> Option<&str> {
        let state = self.snapshot()?.branch_state(branch)?;
        Some(&state.tracking.upstream.as_ref()?.name)
    }

    fn followed_ref(&self, branch: &str) -> Option<&str> {
        let state = self.snapshot()?.branch_state(branch)?;
        Some(&state.tracking.upstream.as_ref()?.full_name)
    }

    pub(super) fn can_change_upstream(&self, branch: &str) -> bool {
        self.followed_ref(branch).is_some() || self.remote_branches().next().is_some()
    }

    pub fn ask_upstream(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t!("upstream.filter").into_owned();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let events = cx.subscribe_in(
            &filter,
            window,
            |view, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        let prompt = UpstreamPrompt {
            chosen: self.followed_ref(branch).map(str::to_owned),
            branch: branch.to_owned(),
            filter,
            _events: events,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::Upstream(prompt));
        cx.notify();
    }

    fn choose_upstream(
        &mut self,
        chosen: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Prompt::Upstream(prompt)) = &mut self.prompt {
            prompt.chosen = chosen;
            // The Enter key saves from there.
            prompt.focus(window, cx);
            cx.notify();
        }
    }

    /// The change the window would make; nothing while the choice is what is followed already.
    pub(super) fn prompted_upstream(&self, prompt: &UpstreamPrompt) -> Option<GitAction> {
        let changed = prompt.chosen.as_deref() != self.followed_ref(&prompt.branch);
        changed.then(|| GitAction::SetUpstream {
            branch: prompt.branch.clone(),
            upstream: prompt.chosen.clone(),
        })
    }
}

/// The window that lists the remote branches.
pub(super) fn upstream_card(
    view: &RepoView,
    prompt: &UpstreamPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, hover, selected) = (theme.muted_foreground, theme.list_hover, theme.list_active);
    let radius = skin(cx).row_radius;
    let row = |id: ElementId, icon: IconName, name: String, note: String, full: Option<String>| {
        let is_chosen = prompt.chosen == full;
        let label = match note.is_empty() {
            true => name.clone(),
            false => format!("{name}, {note}"),
        };
        div()
            .id(id)
            .test_support()
            .aria_label(label)
            .aria_selected(is_chosen)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(zoomed(radius))
            .cursor_pointer()
            .map(|row| match is_chosen {
                true => row.bg(selected),
                false => row.hover(move |row| row.bg(hover)),
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                view.choose_upstream(full.clone(), window, cx)
            }))
            .child(Icon::new(icon).small().text_color(muted))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(div().text_xs().text_color(muted).child(note))
    };
    let wanted = prompt.filter.read(cx).value().trim().to_lowercase();
    let mut rows: Vec<_> = view
        .remote_branches()
        .enumerate()
        .filter(|(_, r)| r.name.to_lowercase().contains(&wanted))
        .map(|(i, r)| {
            let same = match &r.kind {
                RefKind::RemoteBranch { remote } => {
                    r.name.strip_prefix(remote.as_str()) == Some(&format!("/{}", prompt.branch))
                }
                _ => false,
            };
            let note = match same {
                true => t!("upstream.same_name").into_owned(),
                false => String::new(),
            };
            let full = Some(r.full_name.clone());
            row(
                ("upstream", i).into(),
                icons::BRANCH,
                r.name.clone(),
                note,
                full,
            )
        })
        .collect();
    let none_found = rows.is_empty();
    if view.followed_ref(&prompt.branch).is_some() {
        let name = t!("upstream.none").into_owned();
        rows.push(row(
            "upstream-none".into(),
            icons::CLOSE,
            name,
            String::new(),
            None,
        ));
    }
    let list = div()
        .id("upstream-list")
        .max_h(zoomed(260.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(rows);
    let look = match view.prompted_upstream(prompt) {
        Some(_) => Look::Main,
        None => Look::Off,
    };
    let text = t!("upstream.text").into_owned();
    card.child(title(t!("upstream.title", name = prompt.branch)))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone())
                .text_color(muted)
                .child(text),
        )
        .child(
            Input::new(&prompt.filter)
                .id("upstream-filter")
                .prefix(Icon::new(icons::SEARCH).small().text_color(muted))
                .context_menu(edit_menu),
        )
        .when(none_found, |card| {
            let text = t!("upstream.no_match").into_owned();
            card.child(div().text_xs().text_color(muted).child(text))
        })
        .child(list)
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
                t!("upstream.save"),
                look,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}
