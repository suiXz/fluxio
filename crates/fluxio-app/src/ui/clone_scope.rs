//! What a clone receives, chosen in its window.

use std::num::NonZeroU32;

use fluxio_git::create::{CloneRequest, CloneScope};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{AnyElement, App, Context, Entity, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::clone_form::CloneForm;
use super::marks::Mark;
use super::theme::skin;
use super::zoomed;
use crate::i18n::edit_menu;

/// Commits proposed at first.
const LAST: NonZeroU32 = NonZeroU32::new(50).unwrap();
const COUNT_WIDTH: f32 = 72.0;

pub struct ScopeChoice {
    kind: ScopeKind,
    /// How many commits are the last ones.
    pub(super) count: Entity<InputState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeKind {
    Everything,
    FilesOnDemand,
    LastCommits,
}

impl ScopeChoice {
    pub(super) fn new(scope: CloneScope, window: &mut Window, cx: &mut App) -> Self {
        let (kind, count) = match scope {
            CloneScope::Everything => (ScopeKind::Everything, LAST),
            CloneScope::FilesOnDemand => (ScopeKind::FilesOnDemand, LAST),
            CloneScope::LastCommits(count) => (ScopeKind::LastCommits, count),
        };
        let count = count.to_string();
        let count = cx.new(|cx| InputState::new(window, cx).default_value(count));
        Self { kind, count }
    }

    /// The choice; nothing while the number of commits is not one.
    pub(super) fn scope(&self, cx: &App) -> Option<CloneScope> {
        match self.kind {
            ScopeKind::Everything => Some(CloneScope::Everything),
            ScopeKind::FilesOnDemand => Some(CloneScope::FilesOnDemand),
            ScopeKind::LastCommits => {
                let count = self.count.read(cx).value().trim().parse();
                count.ok().map(CloneScope::LastCommits)
            }
        }
    }

    pub(super) fn render(&self, cx: &mut Context<CloneForm>) -> AnyElement {
        let (muted, hover) = (cx.theme().muted_foreground, cx.theme().list_hover);
        let choices = [
            (
                ScopeKind::Everything,
                "clone-everything",
                t!("clone.scope.everything"),
                t!("clone.scope.everything_note"),
            ),
            (
                ScopeKind::FilesOnDemand,
                "clone-on-demand",
                t!("clone.scope.on_demand"),
                t!("clone.scope.on_demand_note"),
            ),
            (
                ScopeKind::LastCommits,
                "clone-last",
                t!("clone.scope.last"),
                t!("clone.scope.last_note"),
            ),
        ];
        let choices = choices.map(|(kind, id, label, note)| {
            let mark = Mark::choice(kind == self.kind);
            div()
                .id(id)
                .test_support()
                .aria_label(format!("{mark} {label}"))
                .flex()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(zoomed(skin(cx).row_radius))
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .on_click(cx.listener(move |form, _, _, cx| {
                    form.scope_mut().kind = kind;
                    cx.notify();
                }))
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label)
                        .child(div().text_xs().text_color(muted).child(note)),
                )
        });
        let count = (self.kind == ScopeKind::LastCommits).then(|| {
            let is_wrong = self.scope(cx).is_none();
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_8()
                .child(div().flex_none().child(t!("clone.scope.count")))
                .child(
                    div().flex_none().w(zoomed(COUNT_WIDTH)).child(
                        Input::new(&self.count)
                            .id("clone-count")
                            .context_menu(edit_menu),
                    ),
                )
                .when(is_wrong, |row| {
                    let text = t!("clone.scope.bad_count").into_owned();
                    row.child(
                        div()
                            .id("clone-count-error")
                            .test_support()
                            .aria_label(text.clone())
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(text),
                    )
                })
        });
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("clone.scope.title")),
            )
            .children(choices)
            .children(count)
            .into_any_element()
    }
}

/// What a clone that leaves something out receives, said while it runs.
pub(super) fn told(request: &CloneRequest) -> Option<String> {
    let scope = match request.scope {
        CloneScope::Everything => None,
        CloneScope::FilesOnDemand => Some(t!("clone.scope.on_demand_told")),
        CloneScope::LastCommits(count) => Some(t!("clone.scope.last_told", count = count)),
    };
    let folders = request.without_folders.then(|| t!("clone.folders_told"));
    let told: Vec<_> = [scope, folders].into_iter().flatten().collect();
    (!told.is_empty()).then(|| told.join(". "))
}
