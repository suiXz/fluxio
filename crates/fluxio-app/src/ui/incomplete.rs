//! A history whose start was never received: where it stops, and how to get the rest.

use fluxio_git::actions::{DEEPER, GitAction};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, Context, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::model::snapshot::RepoSnapshot;

/// The rows that the list has after its last commit.
pub(super) fn rows(snapshot: &RepoSnapshot) -> usize {
    let goes_on = snapshot.is_partial() || snapshot.is_shallow;
    usize::from(goes_on && !snapshot.commits.is_empty())
}

impl RepoView {
    /// Why something that counts commits has to wait, while a long history is being read.
    pub(super) fn reading_reason(&self) -> Option<String> {
        let is_partial = self.snapshot()?.is_partial();
        is_partial.then(|| t!("reading.reason").into_owned())
    }

    /// Says that the rest of the history is needed first, while it is being read.
    pub(super) fn waits_for_history(&mut self, cx: &mut Context<Self>) -> bool {
        let waits = self.reading_reason().is_some();
        if waits {
            let (title, text) = (t!("reading.wait"), t!("reading.wait_text"));
            self.announce(title.into_owned(), text.into_owned(), cx);
        }
        waits
    }

    /// Whether the start of the history is missing.
    pub fn is_shallow(&self) -> bool {
        self.snapshot().is_some_and(|snapshot| snapshot.is_shallow)
    }

    /// Receives older commits: some more, or all of them.
    pub fn deepen(&mut self, whole: bool, cx: &mut Context<Self>) {
        if let Some(remote) = self.remotes().into_iter().next() {
            self.run_action(GitAction::Deepen { remote, whole }, cx);
        }
    }

    fn deepen_button(&self, whole: bool, cx: &Context<Self>) -> AnyElement {
        let (id, text) = match whole {
            true => ("incomplete-all", t!("incomplete.all")),
            false => ("incomplete-more", t!("incomplete.more", count = DEEPER)),
        };
        let look = match self.is_acting() || self.remotes().is_empty() {
            true => Look::Off,
            false => Look::Plain,
        };
        button(id, text, look, cx, move |view, _, cx| {
            view.deepen(whole, cx)
        })
    }
}

/// The band under the last commit.
pub(super) fn render_row(view: &RepoView, cx: &Context<RepoView>) -> AnyElement {
    let is_reading = view.reading_reason().is_some();
    let (id, text) = match is_reading {
        true => ("reading-history", t!("reading.row").into_owned()),
        false => ("incomplete-history", t!("incomplete.end").into_owned()),
    };
    let band = div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .h(zoomed(skin(cx).commit_row))
        .w_full()
        .pl_4()
        .pr_1()
        .flex()
        .items_center()
        .gap_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().foreground.opacity(0.045))
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        )
        .when(!is_reading, |band| {
            band.child(view.deepen_button(false, cx))
                .child(view.deepen_button(true, cx))
        });
    band.into_any_element()
}

/// Says that an answer read from the history may lack its start; nothing when all is there.
pub(super) fn warning(
    id: &'static str,
    view: &RepoView,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    if !view.is_shallow() {
        return None;
    }
    let text = t!("incomplete.answer").into_owned();
    let line = div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(cx.theme().warning)
                .child(text),
        )
        .child(view.deepen_button(true, cx));
    Some(line.into_any_element())
}
