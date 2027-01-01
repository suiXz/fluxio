//! Asks before a pull by rebase changes merges that were never sent: keep them or not, and what to
//! do with the ones changed by hand.

use fluxio_core::GraphBuilder;
use fluxio_git::actions::{GitAction, GitFailure, GitProblem, PullMode};
use fluxio_git::local_merges::{AtStake, LocalMerge, MergeEdits};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, Context, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::graph_cell::{CellContent, NodeStyle, graph_cell};
use super::marks::Mark;
use super::repo_view::RepoView;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::model::geometry::{Dotted, Metrics, lane_x};
use crate::model::graph_column::GraphColumn;

/// The rows of the small graphs are not those of the history behind the window.
const FIRST_ROW: usize = 1 << 40;
const METRICS: Metrics = Metrics {
    row_height: 26.,
    lane_width: 20.,
    corner_radius: 8.,
    margin: 4.,
    zoom: 1.,
};

/// The questions of one pull; nothing was rebased yet.
pub struct MergesPrompt {
    /// The pull that stopped to ask.
    asked: GitAction,
    /// The followed branch: "origin/main".
    upstream: String,
    at_stake: AtStake,
    /// The changes made by hand come first, when there are some.
    asks_edits: bool,
    shows_edits: bool,
    keeps: bool,
    always: bool,
}

impl MergesPrompt {
    /// The same pull, with the answers.
    fn pull(&self, wanted: PullMode, flat: bool) -> Option<GitAction> {
        let mut action = self.asked.clone();
        let GitAction::Pull { mode, accepted, .. } = &mut action else {
            return None;
        };
        *mode = wanted;
        accepted.flat |= flat;
        accepted.edits |= !self.at_stake.edits.is_empty();
        Some(action)
    }

    fn asked_mode(&self) -> PullMode {
        match &self.asked {
            GitAction::Pull { mode, .. } => *mode,
            _ => PullMode::default(),
        }
    }
}

impl RepoView {
    /// Asks what to do with the merges that made a pull stop; false when that is not what
    /// happened, or when another window is open.
    pub(super) fn ask_about_merges(
        &mut self,
        asked: &GitAction,
        failure: Option<&GitFailure>,
    ) -> bool {
        let problem = failure.and_then(|failure| failure.problem.as_ref());
        let (GitAction::Pull { upstream, .. }, Some(GitProblem::MergesAtStake(at_stake))) =
            (asked, problem)
        else {
            return false;
        };
        if self.prompt.is_some() {
            return false;
        }
        self.prompt = Some(Prompt::Merges(MergesPrompt {
            upstream: upstream.trim_start_matches("refs/remotes/").to_owned(),
            asked: asked.clone(),
            asks_edits: !at_stake.edits.is_empty(),
            at_stake: (**at_stake).clone(),
            shows_edits: false,
            keeps: true,
            always: false,
        }));
        true
    }

    fn change_merges_prompt(
        &mut self,
        change: impl FnOnce(&mut MergesPrompt),
        cx: &mut Context<Self>,
    ) {
        if let Some(Prompt::Merges(prompt)) = &mut self.prompt {
            change(prompt);
            cx.notify();
        }
    }

    /// Goes on with the rebase although changes made by hand will go; asks about the merges next.
    fn lose_edits(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Merges(prompt)) = &mut self.prompt else {
            return;
        };
        if !prompt.at_stake.merges.is_empty() {
            prompt.asks_edits = false;
            cx.notify();
            return;
        }
        let action = prompt.pull(prompt.asked_mode(), false);
        self.pull_as_answered(action, cx);
    }

    /// Takes the main answer; false when this window is not open.
    pub(super) fn confirm_merges(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Prompt::Merges(prompt)) = &self.prompt else {
            return false;
        };
        if self.is_acting() {
            return true;
        }
        let (mode, flat) = match (prompt.asks_edits, prompt.keeps) {
            (true, _) => (PullMode::Merge, false),
            (false, true) => (PullMode::RebaseMerges, false),
            (false, false) => (PullMode::Rebase, true),
        };
        let action = prompt.pull(mode, flat);
        if prompt.always && !prompt.asks_edits {
            self.keep_pull_mode(mode, cx);
            self.keep_flat_pulls(flat, cx);
        }
        self.pull_as_answered(action, cx);
        true
    }

    fn pull_as_answered(&mut self, action: Option<GitAction>, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        self.close_prompt(cx);
        if let Some(action) = action {
            self.run_action(action, cx);
        }
    }
}

pub(super) fn merges_card(
    view: &RepoView,
    prompt: &MergesPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    match prompt.asks_edits {
        true => edits_card(prompt, card, cx).into_any_element(),
        false => keep_card(view, prompt, card, cx).into_any_element(),
    }
}

fn text_line(text: String) -> impl IntoElement {
    div()
        .id("prompt-text")
        .test_support()
        .aria_label(text.clone())
        .child(text)
}

/// Says which changes git will lose.
fn edits_card(
    prompt: &MergesPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let edits = &prompt.at_stake.edits;
    let (heading, text) = match edits.as_slice() {
        [merge] => (
            t!("pull.edits.title.one"),
            t!("pull.edits.text.one", title = merge.title),
        ),
        _ => (
            t!("pull.edits.title.other"),
            t!("pull.edits.text.other", count = edits.len()),
        ),
    };
    let names_merges = edits.len() > 1;
    let files = edits.iter().flat_map(|merge| {
        let name = names_merges.then(|| merge.title.clone());
        name.into_iter().chain(merge.files.iter().cloned())
    });
    let files: Vec<String> = files.collect();
    let theme = cx.theme();
    let (muted, list_color) = (theme.muted_foreground, theme.muted);
    let (added, removed) = (theme.success, theme.danger);
    let list = |id: &'static str, height: f32, lines: Vec<String>| {
        div()
            .id(id)
            .flex_none()
            .test_support()
            .aria_label(lines.join("\n"))
            .max_h(zoomed(height))
            .overflow_y_scroll()
            .p_2()
            .rounded(zoomed(skin(cx).row_radius))
            .bg(list_color)
            .font_family(code_font(cx))
            .text_xs()
    };
    let diff = prompt.shows_edits.then(|| {
        let lines: Vec<String> = edits.iter().flat_map(readable).collect();
        let rows = lines.clone().into_iter().map(move |line| {
            let color = match line.chars().next() {
                Some('+') => Some(added),
                Some('-') => Some(removed),
                _ => None,
            };
            div()
                .whitespace_nowrap()
                .when_some(color, |row, color| row.text_color(color))
                // An empty row would have no height.
                .child(if line.is_empty() { " ".into() } else { line })
        });
        list("merges-diff", 220., lines).children(rows)
    });
    let see = match prompt.shows_edits {
        true => t!("pull.edits.hide"),
        false => t!("pull.edits.show"),
    };
    let see = button("merges-show", see, Look::Plain, cx, |view, _, cx| {
        view.change_merges_prompt(|prompt| prompt.shows_edits = !prompt.shows_edits, cx)
    });
    // The buttons stay in sight in a small window.
    let body = div()
        .id("merges-body")
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3()
        .child(text_line(text.into_owned()))
        .child(list("merges-files", 120., files.clone()).children(files))
        .child(div().flex().child(see))
        .children(diff)
        .child(div().text_color(muted).child(t!("pull.edits.note")));
    card.child(title(heading)).child(body).child(buttons([
        cancel(cx),
        button(
            "merges-go-on",
            t!("pull.edits.go_on"),
            Look::Plain,
            cx,
            |view, _, cx| view.lose_edits(cx),
        ),
        confirm(t!("pull.edits.merge"), cx),
    ]))
}

/// The lines that changed, under the name of their file: without the other headers of git.
fn readable(merge: &MergeEdits) -> Vec<String> {
    let mut in_header = false;
    let lines = merge.diff.iter().filter_map(|line| {
        if line.starts_with("diff --git ") {
            in_header = true;
        } else if line.starts_with("@@ ") {
            in_header = false;
        }
        match in_header {
            true => line.strip_prefix("diff --git ").map(|names| {
                // Both names are the same: nothing was renamed.
                let name = names.split_at(names.len() / 2).0;
                name.trim_start_matches("a/").to_owned()
            }),
            false => Some(line.clone()),
        }
    });
    lines.collect()
}

/// Asks whether the merges stay, each answer with what the graph will be.
fn keep_card(
    view: &RepoView,
    prompt: &MergesPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let merges = &prompt.at_stake.merges;
    let Some(merge) = merges.first() else {
        return card;
    };
    let (name, upstream) = (&merge.title, &prompt.upstream);
    let (heading, text, keep, keep_hint) = match merges.len() {
        1 => (
            t!("pull.merges.title.one"),
            t!("pull.merges.text.one", title = name, upstream = upstream),
            t!("pull.merges.keep.one"),
            t!("pull.merges.keep_hint.one"),
        ),
        count => (
            t!("pull.merges.title.other"),
            t!("pull.merges.text.other", count = count, upstream = upstream),
            t!("pull.merges.keep.other"),
            t!("pull.merges.keep_hint.other"),
        ),
    };
    let options = [
        ("merges-keep", true, keep, keep_hint),
        (
            "merges-flat",
            false,
            t!("pull.merges.flat"),
            t!("pull.merges.flat_hint"),
        ),
    ];
    let theme = cx.theme();
    let (border, chosen, muted) = (theme.border, theme.primary, theme.muted_foreground);
    let options = options.map(|(id, keeps, label, hint)| {
        let is_chosen = prompt.keeps == keeps;
        let mark = Mark::choice(is_chosen);
        div()
            .id(id)
            .test_support()
            .aria_label(format!("{mark} {label}"))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(zoomed(skin(cx).row_radius))
            .border_2()
            .border_color(if is_chosen { chosen } else { border })
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.change_merges_prompt(|prompt| prompt.keeps = keeps, cx)
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(mark)
                    .child(div().flex_1().min_w_0().child(label.into_owned())),
            )
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(muted)
                    .child(hint.into_owned()),
            )
            .child(small_graph(view, merge, upstream, keeps, cx))
    });
    let mark = Mark::tick(prompt.always);
    let always = t!("pull.merges.always");
    let body = div()
        .id("merges-body")
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3()
        .child(text_line(text.into_owned()))
        .child(div().flex_none().flex().gap_2().children(options))
        .child(
            div()
                .id("merges-always")
                .test_support()
                .aria_label(format!("{mark} {always}"))
                .flex_none()
                .flex()
                .gap_2()
                .cursor_pointer()
                .on_click(cx.listener(|view, _, _, cx| {
                    view.change_merges_prompt(|prompt| prompt.always = !prompt.always, cx)
                }))
                .child(mark)
                .child(always),
        );
    let answers = buttons([cancel(cx), confirm(t!("pull.button"), cx)]);
    card.child(title(heading)).child(body).child(answers)
}

fn cancel(cx: &Context<RepoView>) -> AnyElement {
    let text = t!("branch.cancel");
    button("prompt-cancel", text, Look::Plain, cx, |view, _, cx| {
        view.close_prompt(cx)
    })
}

fn confirm(text: std::borrow::Cow<'static, str>, cx: &Context<RepoView>) -> AnyElement {
    button(
        "prompt-confirm",
        text,
        Look::Main,
        cx,
        |view, window, cx| view.confirm_prompt(window, cx),
    )
}

/// What the graph will be after the pull, drawn as the big one.
fn small_graph(
    view: &RepoView,
    merge: &LocalMerge,
    upstream: &str,
    keeps: bool,
    cx: &Context<RepoView>,
) -> impl IntoElement {
    const MERGE: u8 = 0;
    const BESIDE: u8 = 1;
    const BROUGHT: u8 = 2;
    const UPSTREAM: u8 = 3;
    let commits = |count: usize| match count {
        1 => t!("history.count.one", count = count).into_owned(),
        _ => t!("history.count.other", count = count).into_owned(),
    };
    let own = merge.beside > 0;
    let base = if own { BESIDE } else { UPSTREAM };
    let mut rows = Vec::new();
    if keeps {
        rows.push((MERGE, vec![base, BROUGHT], merge.title.clone()));
    }
    let brought = (BROUGHT, commits(merge.brought));
    let beside = (BESIDE, commits(merge.beside));
    if keeps {
        rows.extend(own.then(|| (beside.0, vec![UPSTREAM], beside.1)));
        rows.push((brought.0, vec![UPSTREAM], brought.1));
    } else {
        rows.push((brought.0, vec![base], brought.1));
        rows.extend(own.then(|| (beside.0, vec![UPSTREAM], beside.1)));
    }
    rows.push((UPSTREAM, Vec::new(), upstream.to_owned()));
    let mut graph = GraphBuilder::new(None);
    let lanes = if keeps { 2 } else { 1 };
    let column = GraphColumn {
        metrics: METRICS,
        width: lane_x(lanes - 1, &METRICS) + lane_x(0, &METRICS),
        pile: None,
    };
    let column = column.scaled(view.zoom());
    let first = FIRST_ROW + if keeps { 0 } else { rows.len() };
    let rows = rows.into_iter().enumerate().map(|(ix, row)| {
        let (id, parents, label) = row;
        let content = CellContent {
            node: match id {
                MERGE => NodeStyle::MergeDot,
                _ => NodeStyle::Initials(String::new()),
            },
            dotted: Dotted::default(),
            opacity: None,
            bright: None,
        };
        let row = graph.push(&id, &parents);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(graph_cell(first + ix, &row, content, column, cx))
            .child(div().flex_1().min_w_0().truncate().child(label))
    });
    let rows: Vec<_> = rows.collect();
    div()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().background)
        .text_xs()
        .children(rows)
}
