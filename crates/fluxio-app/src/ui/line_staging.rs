//! Stages, unstages or reverts part of a file, from its diff: a hunk, or the lines the user selects.

use std::borrow::Cow;
use std::collections::BTreeSet;

use fluxio_core::{ChangeArea, ChangeStatus, CommitId, DiffLine, DiffSource, LineKind};
use fluxio_git::actions::GitAction;
use fluxio_git::discard::DiscardedPart;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, SharedString, TestSupportExt, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::skin;
use super::working::small_button;
use super::zoomed;
use crate::i18n::explain_read_error;

/// What can be done with parts of the open diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Taking {
    Stage,
    Unstage,
    /// Takes them back from the files, where this commit brought them.
    Revert(CommitId),
}

impl Taking {
    fn hunk_text(&self) -> Cow<'static, str> {
        match self {
            Taking::Stage => t!("lines.stage_hunk"),
            Taking::Unstage => t!("lines.unstage_hunk"),
            Taking::Revert(_) => t!("lines.revert_hunk"),
        }
    }

    fn lines_text(&self) -> Cow<'static, str> {
        match self {
            Taking::Stage => t!("lines.stage"),
            Taking::Unstage => t!("lines.unstage"),
            Taking::Revert(_) => t!("lines.revert"),
        }
    }

    /// Sign and name of the button of one line.
    fn line_button(&self, kind: LineKind) -> (Sign, Cow<'static, str>) {
        match self {
            Taking::Stage => (Sign::Add, t!("lines.stage_line")),
            Taking::Unstage => (Sign::Remove, t!("lines.unstage_line")),
            // What happens to the line in the file.
            Taking::Revert(_) if kind == LineKind::Added => (Sign::Remove, t!("lines.revert_line")),
            Taking::Revert(_) => (Sign::Add, t!("lines.revert_line")),
        }
    }
}

/// Position of a line: its hunk, then its place in the hunk.
pub type LinePosition = (usize, usize);

/// Lines selected in the open diff.
#[derive(Default)]
pub(super) struct LineSelection {
    lines: BTreeSet<LinePosition>,
    /// Where a click with ⇧ starts from.
    anchor: Option<LinePosition>,
}

impl LineSelection {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

impl RepoView {
    /// Group of the file whose diff is open, when parts of it can be staged or unstaged.
    pub(super) fn splittable_area(&self) -> Option<ChangeArea> {
        let (path, source) = self.open_diff_source()?;
        let DiffSource::Working(area) = *source else {
            return None;
        };
        let change = self.working.files(area).iter().find(|c| c.path == path)?;
        let whole_only = match change.status {
            ChangeStatus::Conflicted => true,
            ChangeStatus::Deleted => area == ChangeArea::Staged,
            _ => change.is_binary,
        };
        (!whole_only).then_some(area)
    }

    /// What the lines of the open diff can be taken for, if they can be taken alone.
    pub(super) fn taking(&self) -> Option<Taking> {
        if let Some((path, DiffSource::Commit(id))) = self.open_diff_source() {
            return self
                .reverts_lines(path, id)
                .then(|| Taking::Revert(id.clone()));
        }
        Some(match self.splittable_area()? {
            ChangeArea::Unstaged => Taking::Stage,
            ChangeArea::Staged => Taking::Unstage,
        })
    }

    pub fn is_line_selected(&self, line: LinePosition) -> bool {
        self.line_selection.lines.contains(&line)
    }

    /// A click chooses the line, unless it selected text.
    pub(super) fn click_line(
        &mut self,
        line: LinePosition,
        event: &ClickEvent,
        cx: &mut Context<Self>,
    ) {
        let shift = event.modifiers().shift;
        match event.click_count() {
            0 | 1 if self.code_selection.is_empty() => self.select_line(line, shift, cx),
            // A word is being selected: the first click did not mean the line.
            2 if !shift => self.select_line(line, false, cx),
            _ => {}
        }
    }

    /// Selects a changed line or not; with ⇧, selects every changed line from the last one clicked.
    pub fn select_line(&mut self, line: LinePosition, extend: bool, cx: &mut Context<Self>) {
        if self.taking().is_none() {
            return;
        }
        let Some(doc) = self.diff_document() else {
            return;
        };
        let anchor = self.line_selection.anchor.filter(|_| extend);
        let Some(anchor) = anchor else {
            if !self.line_selection.lines.remove(&line) {
                self.line_selection.lines.insert(line);
            }
            self.line_selection.anchor = Some(line);
            cx.notify();
            return;
        };
        let range = anchor.min(line)..=anchor.max(line);
        let positions = doc.diff.hunks.iter().enumerate().flat_map(|(h, hunk)| {
            let lines = hunk.lines.iter().enumerate();
            lines.filter_map(move |(l, line)| (line.kind != LineKind::Context).then_some((h, l)))
        });
        let added: Vec<_> = positions
            .filter(|position| range.contains(position))
            .collect();
        self.line_selection.lines.extend(added);
        cx.notify();
    }

    /// Text of the selected lines, in the order of the file.
    pub(super) fn selected_lines_text(&self) -> Option<String> {
        let doc = self.diff_document()?;
        let lines = self.line_selection.lines.iter();
        let lines: Vec<&str> = lines
            .filter_map(|&(h, l)| Some(doc.diff.hunks.get(h)?.lines.get(l)?.content.as_str()))
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    pub(super) fn clear_line_selection(&mut self, cx: &mut Context<Self>) {
        self.line_selection.clear();
        cx.notify();
    }

    /// Stages, unstages or reverts a hunk of the open diff.
    pub fn take_hunk(&mut self, hunk: usize, cx: &mut Context<Self>) {
        let doc = self.diff_document();
        if let Some(hunk) = doc.and_then(|doc| doc.diff.hunks.get(hunk)) {
            self.take_lines(hunk.lines.clone(), DiscardedPart::Hunk, cx);
        }
    }

    /// Stages, unstages or reverts the selected lines of the open diff.
    pub fn take_selected_lines(&mut self, cx: &mut Context<Self>) {
        let lines = self.selected_lines();
        let part = DiscardedPart::Lines(lines.len());
        self.take_lines(lines, part, cx);
    }

    pub(super) fn selected_lines(&self) -> Vec<DiffLine> {
        let Some(doc) = self.diff_document() else {
            return Vec::new();
        };
        let lines = self.line_selection.lines.iter();
        let lines = lines.filter_map(|&(h, l)| doc.diff.hunks.get(h)?.lines.get(l).cloned());
        lines.collect()
    }

    /// Takes one line; a selected line takes the whole selection along.
    pub fn take_line(&mut self, position: LinePosition, cx: &mut Context<Self>) {
        if self.is_line_selected(position) {
            self.take_selected_lines(cx);
            return;
        }
        let (h, l) = position;
        let hunks = self.diff_document().map(|doc| &doc.diff.hunks);
        let line = hunks.and_then(|hunks| hunks.get(h)?.lines.get(l));
        if let Some(line) = line.cloned() {
            self.take_lines(vec![line], DiscardedPart::Lines(1), cx);
        }
    }

    fn take_lines(&mut self, lines: Vec<DiffLine>, part: DiscardedPart, cx: &mut Context<Self>) {
        if let Some(Taking::Revert(id)) = self.taking() {
            return self.revert_lines(id, lines, part, cx);
        }
        let Some(area) = self.splittable_area() else {
            return;
        };
        let Some(path) = self.diff_path().map(str::to_owned) else {
            return;
        };
        self.line_selection.clear();
        let reader = self.reader.clone();
        let file = path.clone();
        let task = cx.background_spawn(async move { reader.partial_patch(area, &file, &lines) });
        self._patch = Some(cx.spawn(async move |this, cx| {
            let patch = task.await;
            let _ = this.update(cx, |view, cx| match patch {
                Ok(Some(patch)) => {
                    let reverse = area == ChangeArea::Staged;
                    view.run_action(GitAction::Patch { patch, reverse }, cx)
                }
                Ok(None) => view.toggle_staged(area, &path, cx),
                Err(err) => view.show_failure(area_failure(area), explain_read_error(&err), cx),
            });
        }));
        cx.notify();
    }
}

fn area_failure(area: ChangeArea) -> String {
    match area {
        ChangeArea::Unstaged => t!("stage.failed"),
        ChangeArea::Staged => t!("unstage.failed"),
    }
    .into_owned()
}

/// Button in the margin of a changed line, shown while the pointer is over the line.
pub(super) fn margin_button(
    view: &RepoView,
    position: LinePosition,
    kind: LineKind,
    group: SharedString,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let taking = view.taking().filter(|_| kind != LineKind::Context)?;
    let (sign, label) = taking.line_button(kind);
    let theme = cx.theme();
    Some(
        div()
            .id(ElementId::Name(format!("take-{group}").into()))
            .test_support()
            .aria_label(label)
            .absolute()
            .left(zoomed(2.))
            .top(zoomed(2.))
            .size(zoomed(16.))
            .rounded(zoomed(skin(cx).button_radius))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .bg(theme.primary)
            .text_color(theme.primary_foreground)
            .cursor_pointer()
            .opacity(0.)
            .group_hover(group, |button| button.opacity(1.))
            .on_click(cx.listener(move |view, _, _, cx| {
                cx.stop_propagation();
                view.take_line(position, cx)
            }))
            .child(sign.sized(10.))
            .into_any_element(),
    )
}

/// Button at the end of a hunk header.
pub(super) fn hunk_button(
    view: &RepoView,
    hunk: usize,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let taking = view.taking()?;
    let text = taking.hunk_text();
    let button = small_button(
        ("take-hunk", hunk).into(),
        text.to_string(),
        text.into_owned(),
        cx,
        move |view, _, cx| view.take_hunk(hunk, cx),
    );
    let discard = (taking == Taking::Stage).then(|| {
        let ask = move |view: &mut RepoView, window: &mut Window, cx: &mut Context<RepoView>| {
            view.ask_discard_hunk(hunk, window, cx)
        };
        discard_button(("discard-hunk", hunk).into(), ask, cx)
    });
    let theme = cx.theme();
    // Stands out on the gray of the header.
    let frame = || {
        div()
            .rounded(zoomed(skin(cx).button_radius))
            .bg(theme.background)
    };
    Some(
        div()
            .flex_none()
            .flex()
            .gap_1()
            .children(discard.map(|button| frame().child(button)))
            .child(frame().text_color(theme.foreground).child(button))
            .into_any_element(),
    )
}

fn discard_button(
    id: ElementId,
    ask: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
    cx: &Context<RepoView>,
) -> AnyElement {
    let text = t!("discard.some.button");
    let button = small_button(id, text.to_string(), text.into_owned(), cx, ask);
    let red = div().text_color(cx.theme().danger);
    red.child(button).into_any_element()
}

/// Bar under the diff while lines are selected.
pub(super) fn selection_bar(view: &RepoView, cx: &Context<RepoView>) -> Option<AnyElement> {
    let taking = view.taking()?;
    let count = view.line_selection.lines.len();
    if count == 0 {
        return None;
    }
    let text = taking.lines_text();
    let discard = (taking == Taking::Stage).then(|| {
        discard_button(
            "discard-lines".into(),
            |view, window, cx| view.ask_discard_selected(window, cx),
            cx,
        )
    });
    let form = if count == 1 { "one" } else { "other" };
    let selected = t!(format!("lines.selected.{form}"), count = count).into_owned();
    let button = small_button(
        "take-lines".into(),
        text.to_string(),
        text.into_owned(),
        cx,
        |view, _, cx| view.take_selected_lines(cx),
    );
    Some(
        div()
            .id("line-selection")
            .test_support()
            .aria_label(selected.clone())
            .flex_none()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(border(cx))
            .child(selected)
            .child(div().flex().gap_1().children(discard).child(button))
            .into_any_element(),
    )
}

fn border(cx: &App) -> gpui_kit::Hsla {
    cx.theme().border
}
