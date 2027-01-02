//! One pull request, in the right panel.

use fluxio_core::{Check, CheckState, PullRequest};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, ParentElement, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::explain;
use super::rows::{state_color, state_sign, state_text};
use crate::ui::branch_actions::{Look, button};
use crate::ui::repo_view::RepoView;
use crate::ui::signs::{Sign, sign_button};
use crate::ui::theme::{code_font, skin};
use crate::ui::zoomed;

pub(in crate::ui) fn render(
    view: &RepoView,
    pull: &PullRequest,
    panel: impl ParentElement + IntoElement,
    cx: &Context<RepoView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let number = view.pulls.number(pull.number);
    let what = match pull.is_draft {
        true => t!("forge.pull.draft"),
        false => t!("forge.pull.open"),
    };
    let heading = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("pull-number")
                .test_support()
                .aria_label(number.clone())
                .flex_1()
                .text_color(muted)
                .child(format!("{number}, {what}")),
        )
        .child(
            sign_button("pull-close", Sign::Close, t!("forge.close"), cx)
                .on_click(cx.listener(|view, _, _, cx| view.close_pull(cx))),
        );
    let branches = format!("{} → {}", source_name(view, pull), pull.target);
    let page = pull.page.clone();
    panel
        .child(heading)
        .child(
            div()
                .id("pull-title")
                .test_support()
                .aria_label(pull.title.clone())
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(pull.title.clone()),
        )
        .child(
            div().child(pull.author.clone()).child(
                div()
                    .id("pull-branches")
                    .test_support()
                    .aria_label(branches.clone())
                    .text_xs()
                    .text_color(muted)
                    .font_family(code_font(cx))
                    .child(branches),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(checks(view, pull, cx)),
        )
        .child(div().flex().justify_end().child(button(
            "pull-page",
            t!("forge.open_page"),
            Look::Plain,
            cx,
            move |_: &mut RepoView, _, cx| cx.open_url(&page),
        )))
        .into_any_element()
}

/// The branch of a pull request, with its fork when it comes from one.
fn source_name(view: &RepoView, pull: &PullRequest) -> String {
    let branch = &pull.source.branch;
    match &pull.source.repo {
        Some(repo) if view.pulls.is_here(repo) => branch.clone(),
        Some(repo) => format!("{repo}:{branch}"),
        None => t!("forge.pull.gone_fork", branch = branch).into_owned(),
    }
}

fn checks(view: &RepoView, pull: &PullRequest, cx: &Context<RepoView>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (said, rows) = match view.pulls.checks(pull) {
        None => (t!("forge.reading").into_owned(), Vec::new()),
        Some(Err(error)) => (explain(error), Vec::new()),
        Some(Ok(checks)) if checks.is_empty() => (state_text(CheckState::Nothing), Vec::new()),
        Some(Ok(checks)) => {
            let counted = checks.iter().filter(|c| c.state != CheckState::Nothing);
            let passed = checks.iter().filter(|c| c.state == CheckState::Passed);
            let (count, all) = (passed.count(), counted.count());
            let said = t!("forge.checks.count", count = count, all = all);
            let rows = checks.iter().enumerate();
            let rows = rows.map(|(i, check)| check_row(i, check, cx)).collect();
            (said.into_owned(), rows)
        }
    };
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .gap_2()
                .pb_1()
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("forge.checks.title").into_owned()),
                )
                .child(
                    div()
                        .id("pull-checks")
                        .test_support()
                        .aria_label(said.clone())
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_right()
                        .text_color(muted)
                        .child(said),
                ),
        )
        .children(rows)
        .into_any_element()
}

fn check_row(i: usize, check: &Check, cx: &Context<RepoView>) -> AnyElement {
    let color = state_color(check.state, cx);
    let hover = cx.theme().list_hover;
    let says = format!("{}, {}", check.name, state_text(check.state));
    // Only the pages of the web are opened: a service may send anything.
    let page = check.page.clone();
    let page = page.filter(|page| page.starts_with("https://") || page.starts_with("http://"));
    div()
        .id(ElementId::from(("pull-check", i)))
        .test_support()
        .aria_label(says)
        .h(zoomed(skin(cx).ref_row))
        .rounded(zoomed(skin(cx).row_radius))
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(zoomed(14.))
                .flex_none()
                .flex()
                .justify_center()
                .children(state_sign(Some(check.state), color)),
        )
        .child(div().min_w_0().truncate().child(check.name.clone()))
        .when_some(page, |row, page| {
            row.cursor_pointer()
                .hover(move |row| row.bg(hover))
                .on_click(move |_, _, cx| cx.open_url(&page))
        })
        .into_any_element()
}
