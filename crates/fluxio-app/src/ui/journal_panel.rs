//! The journal of the git commands, in the panel under the graph.

use fluxio_git::journal::RanCommand;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, FontWeight, ListAlignment, ListOffset, ListState,
    TestSupportExt, Window, div, list, prelude::*, px,
};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::model::format::{clock, lasted};
use crate::model::git_journal::{ActionEnd, GitJournal, JournalEntry, end_text, gone_lines};

const ROW: f32 = 28.0;
const TIME: f32 = 38.0;
const NAME: f32 = 170.0;
/// Rows measured out of sight, so that scrolling does not blink.
const AHEAD: f32 = 200.0;
/// The last lines shown of an answer: the others are in what is copied.
const MOST_LINES: usize = 200;

/// The journal of a repository, and what is shown of it.
pub(super) struct JournalPanel {
    journal: GitJournal,
    /// The entry whose commands are shown.
    open: Option<usize>,
    only_failures: bool,
    list: ListState,
}

impl Default for JournalPanel {
    fn default() -> Self {
        Self {
            journal: GitJournal::default(),
            open: None,
            only_failures: false,
            list: ListState::new(0, ListAlignment::Top, px(AHEAD)),
        }
    }
}

impl JournalPanel {
    fn shown(&self) -> impl Iterator<Item = &JournalEntry> {
        self.journal.shown(self.only_failures)
    }

    /// Draws the row of an entry again, now of another height.
    fn remeasure(&self, id: Option<usize>) {
        if let Some(index) = self.shown().position(|entry| Some(entry.id) == id) {
            self.list.remeasure_items(index..index + 1);
        }
    }

    fn open(&mut self, id: Option<usize>) {
        let before = std::mem::replace(&mut self.open, id);
        self.remeasure(before);
        self.remeasure(id);
    }

    fn filter(&mut self, only_failures: bool) {
        self.only_failures = only_failures;
        self.list.reset(self.shown().count());
    }
}

impl RepoView {
    pub fn journal(&self) -> &GitJournal {
        &self.journal.journal
    }

    /// Whether the journal is on screen.
    pub fn is_journal_shown(&self) -> bool {
        self.terminal.shows_journal()
    }

    /// Keeps what an action ran, and gives its place in the journal.
    pub(super) fn note_commands(
        &mut self,
        name: String,
        end: ActionEnd,
        is_automatic: bool,
        commands: Vec<RanCommand>,
    ) -> Option<usize> {
        let panel = &mut self.journal;
        let before = panel.shown().count();
        let id = panel.journal.add(name, end, is_automatic, commands)?;
        if panel.only_failures && end != ActionEnd::Failed {
            // One that left by its age may have been a failure.
            let after = panel.shown().count();
            panel.list.splice(after..before, 0);
            return Some(id);
        }
        let top = panel.list.logical_scroll_top();
        panel.list.splice(0..0, 1);
        let count = panel.shown().count();
        panel.list.splice(count..before + 1, 0);
        // What is read stays in place; at the top, the new one shows.
        if top.item_ix == 0 && top.offset_in_item <= px(0.) {
            panel.list.scroll_to(ListOffset::default());
        }
        Some(id)
    }

    /// Opens the journal on an entry.
    pub(super) fn show_in_journal(&mut self, id: usize, cx: &mut Context<Self>) {
        self.journal.filter(false);
        self.journal.open(Some(id));
        if let Some(item_ix) = self.journal.shown().position(|entry| entry.id == id) {
            let offset_in_item = px(0.);
            self.journal.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item,
            });
        }
        self.show_journal(cx);
    }
}

/// The two filters, at the end of the bar.
pub(super) fn filters(view: &RepoView, cx: &mut Context<RepoView>) -> [AnyElement; 2] {
    let failures = view.journal.journal.shown(true).count();
    let label = match failures {
        0 => t!("journal.failures"),
        _ => t!("journal.failures_count", count = failures),
    };
    [
        ("journal-all", t!("journal.all"), false),
        ("journal-failures", label, true),
    ]
    .map(|(id, label, only_failures)| {
        let theme = cx.theme();
        let (hover, is_on) = (
            theme.list_hover,
            view.journal.only_failures == only_failures,
        );
        div()
            .id(id)
            .test_support()
            .aria_label(label.to_string())
            .aria_selected(is_on)
            .h(zoomed(super::terminal_panel::TAB))
            .px(zoomed(10.))
            .flex()
            .flex_none()
            .items_center()
            .rounded(zoomed(skin(cx).row_radius))
            .cursor_pointer()
            .map(|filter| match is_on {
                true => filter.bg(theme.accent),
                false => filter
                    .text_color(theme.muted_foreground)
                    .hover(move |filter| filter.bg(hover)),
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.journal.filter(only_failures);
                cx.notify();
            }))
            .child(label.to_string())
            .into_any_element()
    })
}

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let panel = &view.journal;
    if panel.shown().next().is_none() {
        let text = match panel.only_failures {
            true => t!("journal.no_failure"),
            false => t!("journal.empty"),
        };
        return div()
            .id("journal-empty")
            .test_support()
            .aria_label(text.to_string())
            .p_3()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text.to_string())
            .into_any_element();
    }
    let row = cx.processor(|view: &mut RepoView, index: usize, _: &mut Window, cx| {
        let entry = view.journal.shown().nth(index);
        let entry = entry.map(|entry| render_entry(entry, view.journal.open == Some(entry.id), cx));
        entry.unwrap_or_else(|| div().into_any_element())
    });
    div()
        .id("journal")
        .test_support()
        .size_full()
        .px_2()
        .pb_2()
        .text_xs()
        .child(list(panel.list.clone(), row).size_full())
        .into_any_element()
}

fn render_entry(entry: &JournalEntry, is_open: bool, cx: &Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let (id, muted, hover) = (entry.id, theme.muted_foreground, theme.list_hover);
    let (sign, color) = match entry.end {
        ActionEnd::Done => (Sign::Check, theme.success),
        ActionEnd::Failed => (Sign::Alert, theme.danger),
        ActionEnd::Stopped => (Sign::Close, muted),
    };
    let summary = entry.summary();
    let name = match entry.is_automatic {
        true => format!("{} ({})", entry.name, t!("journal.auto")),
        false => entry.name.clone(),
    };
    let end = match entry.end {
        ActionEnd::Done => t!("journal.done"),
        ActionEnd::Failed => t!("journal.failed"),
        ActionEnd::Stopped => t!("journal.end.stopped"),
    };
    let row = div()
        .id(("journal-entry", id))
        .test_support()
        .aria_label(format!("{name}, {end}, {summary}"))
        .aria_expanded(is_open)
        .h(zoomed(ROW))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .when(!is_open, |row| row.hover(move |row| row.bg(hover)))
        .on_click(cx.listener(move |view, _, _, cx| {
            let is_open = view.journal.open == Some(id);
            view.journal.open((!is_open).then_some(id));
            cx.notify();
        }))
        .child(
            div()
                .flex_none()
                .w(zoomed(TIME))
                .text_color(muted)
                .children(entry.began().map(clock)),
        )
        .child(div().flex_none().text_color(color).child(sign))
        .child(
            div()
                .flex_none()
                .w(zoomed(NAME))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(entry.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(code_font(cx))
                .text_color(muted)
                .child(summary),
        )
        .when(entry.is_automatic, |row| {
            let auto = t!("journal.auto").into_owned();
            row.child(div().flex_none().text_color(muted).child(auto))
        })
        .child(
            div()
                .flex_none()
                .text_color(muted)
                .child(lasted(entry.lasted())),
        );
    div()
        .w_full()
        .rounded(zoomed(skin(cx).row_radius))
        .when(is_open, |all| all.bg(theme.muted))
        .child(row)
        .when(is_open, |all| all.child(details(entry, cx)))
        .into_any_element()
}

/// Every command of an entry, with what git answered.
fn details(entry: &JournalEntry, cx: &Context<RepoView>) -> AnyElement {
    let id = entry.id;
    let copy = |name: &'static str, label, text: String| {
        button((name, id), label, Look::Plain, cx, move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
    };
    let commands = entry.commands.iter().enumerate();
    div()
        .px_2()
        .pb_2()
        .flex()
        .flex_col()
        .gap_2()
        .children(commands.map(|(index, command)| answer(id, index, command, cx)))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(copy(
                    "journal-copy",
                    t!("journal.copy_command"),
                    entry.lines(),
                ))
                .child(copy(
                    "journal-copy-all",
                    t!("journal.copy_all"),
                    entry.whole_text(),
                )),
        )
        .into_any_element()
}

fn answer(id: usize, index: usize, command: &RanCommand, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let count = command.said.lines().count();
    let hidden = count.saturating_sub(MOST_LINES);
    let lines = command.said.lines().skip(hidden).map(|line| {
        // An empty line keeps its height.
        let line = if line.is_empty() { " " } else { line };
        div().child(line.to_owned())
    });
    let gone = gone_lines(command).take(MOST_LINES).enumerate();
    let is_cut = hidden > 0 || command.is_cut;
    let end = format!("{}, {}", end_text(command.end), lasted(command.lasted));
    // A long list of files would be slow to draw.
    let typed: String = command.line.chars().take(2000).collect();
    div()
        .id(gpui_kit::ElementId::from(format!(
            "journal-answer-{id}-{index}"
        )))
        .test_support()
        .aria_label(command.said.clone())
        .px_2()
        .py_1()
        .flex()
        .flex_col()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(theme.background)
        .font_family(code_font(cx))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(format!("$ {typed}")),
        )
        .children(is_cut.then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child(t!("journal.cut").into_owned())
        }))
        .children(lines)
        .children(gone.map(|line| {
            div()
                .id(format!("journal-gone-{id}-{index}-{}", line.0))
                .test_support()
                .aria_label(line.1.clone())
                .child(line.1)
        }))
        .child(div().text_color(theme.muted_foreground).child(end))
        .into_any_element()
}
