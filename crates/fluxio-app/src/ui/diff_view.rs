use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use fluxio_core::{
    CommitId, DiffLine, FileDiff, LfsSizes, LineEnding, LineKind, RepositoryReader, SubmoduleLog,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{ActiveTheme, Icon, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, FontWeight, HighlightStyle, Hsla,
    SharedString, TestSupportExt, Window, combine_highlights, div, point, prelude::*, px, size,
};
use rust_i18n::t;

use super::code_selection::{code_menu, code_text, code_view, starts_selection};
use super::detail_panel::lfs_mark;
use super::highlight::{LineHighlights, highlight_lines, language_for};
use super::line_staging::{LinePosition, hunk_button, margin_button, selection_bar};
use super::repo_view::RepoView;
use super::theme::{code_font, rgb_hex, skin};
use super::{scrolling, zoomed};
use crate::model::diff_rows::{changed_words, pair_lines};
use crate::model::format::size_text;
use crate::model::search::find_ranges;
use crate::model::text_selection::Pane;
use crate::settings::DiffLayout;

/// Diffs longer than this are cut, to keep the window responsive.
pub const MAX_DIFF_LINES: usize = 20_000;
/// Longer diffs are shown without syntax colors, to appear at once.
pub const MAX_HIGHLIGHTED_LINES: usize = 5_000;
pub(super) const LINE_HEIGHT: f32 = 20.0;
/// Bar above a diff or a blame: the file, then the buttons.
pub(super) const HEADER_HEIGHT: f32 = 48.0;
const BUTTON_HEIGHT: f32 = 26.0;
const BUTTON_TEXT: f32 = 12.0;
const NUMBER_WIDTH: f32 = 44.0;
const ADDED: u32 = 0x2EA043;
const REMOVED: u32 = 0xF85149;

/// One row of the diff list: a hunk header or a line of a hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffItem {
    Header(usize),
    Line(usize, usize),
}

/// One row of the side-by-side list: a hunk header, or an old and a new line of a hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitItem {
    Header(usize),
    Pair(usize, Option<usize>, Option<usize>),
}

/// A submodule moved from one commit to another, and the commits between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmoduleDiff {
    pub from: Option<CommitId>,
    pub to: Option<CommitId>,
    /// None when the submodule is not cloned, or lacks one of the commits.
    pub log: Option<SubmoduleLog>,
}

/// A text searched in the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchedText {
    pub text: String,
    pub ignore_case: bool,
}

/// A place where a changed line has the searched text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Find {
    pub hunk: usize,
    pub line: usize,
    pub range: Range<usize>,
}

/// A file diff prepared for display: flat rows, highlights and hunk positions.
pub struct DiffDocument {
    /// Set when the file is a submodule: shown as commits, not lines.
    pub submodule: Option<SubmoduleDiff>,
    pub diff: FileDiff,
    pub items: Vec<DiffItem>,
    pub split_items: Vec<SplitItem>,
    pub highlights: Vec<Vec<LineHighlights>>,
    /// Byte ranges of the words changed on each line, against the line facing it.
    pub words: Vec<Vec<Vec<Range<usize>>>>,
    /// Places of the searched text in the changed lines.
    pub finds: Vec<Find>,
    /// Byte ranges of the searched text on each line; empty when nothing is searched.
    marks: Vec<Vec<Vec<Range<usize>>>>,
    pub hunk_rows: Vec<usize>,
    pub split_hunk_rows: Vec<usize>,
    pub truncated: bool,
    /// Syntax colors were chosen for a dark background.
    pub dark: bool,
}

impl DiffDocument {
    /// Built off the UI thread: highlighting a long file takes time.
    pub fn new(diff: FileDiff, dark: bool) -> Self {
        let language = language_for(&diff.path);
        let mut items = Vec::new();
        let mut hunk_rows = Vec::new();
        let mut truncated = false;
        'hunks: for (h, hunk) in diff.hunks.iter().enumerate() {
            hunk_rows.push(items.len());
            items.push(DiffItem::Header(h));
            for l in 0..hunk.lines.len() {
                if items.len() >= MAX_DIFF_LINES {
                    truncated = true;
                    break 'hunks;
                }
                items.push(DiffItem::Line(h, l));
            }
        }
        let mut split_items = Vec::new();
        let mut split_hunk_rows = Vec::new();
        let pairs: Vec<_> = diff.hunks.iter().map(|h| pair_lines(&h.lines)).collect();
        'split: for (h, rows) in pairs.iter().enumerate() {
            split_hunk_rows.push(split_items.len());
            split_items.push(SplitItem::Header(h));
            for &(old, new) in rows {
                if split_items.len() >= MAX_DIFF_LINES {
                    truncated = true;
                    break 'split;
                }
                split_items.push(SplitItem::Pair(h, old, new));
            }
        }
        let total: usize = diff.hunks.iter().map(|h| h.lines.len()).sum();
        let small = total <= MAX_HIGHLIGHTED_LINES;
        let words = diff
            .hunks
            .iter()
            .zip(&pairs)
            .map(|(hunk, rows)| {
                let mut words = vec![Vec::new(); hunk.lines.len()];
                for &(old, new) in rows.iter().filter(|_| small) {
                    if let (Some(o), Some(n)) = (old, new)
                        && hunk.lines[o].kind == LineKind::Removed
                    {
                        (words[o], words[n]) =
                            changed_words(&hunk.lines[o].content, &hunk.lines[n].content);
                    }
                }
                words
            })
            .collect();
        let language = language.filter(|_| small);
        let highlights = diff
            .hunks
            .iter()
            .map(|hunk| match language {
                Some(language) => highlight_hunk(language, &hunk.lines, dark),
                None => vec![Vec::new(); hunk.lines.len()],
            })
            .collect();
        Self {
            submodule: None,
            diff,
            items,
            split_items,
            highlights,
            words,
            finds: Vec::new(),
            marks: Vec::new(),
            hunk_rows,
            split_hunk_rows,
            truncated,
            dark,
        }
    }

    /// Looks for the searched text: marked on every line, stepped through on the changed ones.
    pub fn with_finds(mut self, searched: Option<&SearchedText>) -> Self {
        let Some(searched) = searched else {
            return self;
        };
        let ranges =
            |line: &DiffLine| find_ranges(&line.content, &searched.text, searched.ignore_case);
        let hunks = self.diff.hunks.iter();
        self.marks = hunks
            .map(|h| h.lines.iter().map(ranges).collect())
            .collect();
        for item in &self.items {
            let DiffItem::Line(hunk, line) = *item else {
                continue;
            };
            if self.diff.hunks[hunk].lines[line].kind != LineKind::Context {
                let ranges = self.marks[hunk][line].iter().cloned();
                self.finds
                    .extend(ranges.map(|range| Find { hunk, line, range }));
            }
        }
        self
    }

    /// Row of a line in the given layout; none when the diff was cut before it.
    pub fn line_row(&self, hunk: usize, line: usize, layout: DiffLayout) -> Option<usize> {
        match layout {
            DiffLayout::Unified => {
                let wanted = DiffItem::Line(hunk, line);
                self.items.iter().position(|item| *item == wanted)
            }
            DiffLayout::Split => self.split_items.iter().position(|item| match *item {
                SplitItem::Pair(h, old, new) => {
                    h == hunk && (old == Some(line) || new == Some(line))
                }
                SplitItem::Header(_) => false,
            }),
        }
    }

    /// Reads the commits between the two commits of a submodule, when the file is one.
    pub fn with_submodule_log(mut self, reader: &dyn RepositoryReader) -> Self {
        let Some((from, to)) = self.diff.submodule_commits() else {
            return self;
        };
        let log = match (&from, &to) {
            (Some(from), Some(to)) => reader
                .submodule_log(&self.diff.path, from, to)
                .ok()
                .flatten(),
            _ => None,
        };
        self.submodule = Some(SubmoduleDiff { from, to, log });
        self
    }

    /// Row of each hunk header in the given layout.
    pub fn hunk_rows(&self, layout: DiffLayout) -> &[usize] {
        match layout {
            DiffLayout::Unified => &self.hunk_rows,
            DiffLayout::Split => &self.split_hunk_rows,
        }
    }

    pub fn row_count(&self, layout: DiffLayout) -> usize {
        match layout {
            DiffLayout::Unified => self.items.len(),
            DiffLayout::Split => self.split_items.len(),
        }
    }
}

/// Highlights the old side (context and removed lines) and the new side separately.
fn highlight_hunk(language: &str, lines: &[DiffLine], dark: bool) -> Vec<LineHighlights> {
    let mut result = vec![Vec::new(); lines.len()];
    for side in [LineKind::Removed, LineKind::Added] {
        let indices: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].kind == LineKind::Context || lines[i].kind == side)
            .take(MAX_DIFF_LINES)
            .collect();
        let texts: Vec<&str> = indices.iter().map(|&i| lines[i].content.as_str()).collect();
        for (i, styles) in indices
            .into_iter()
            .zip(highlight_lines(language, &texts, dark))
        {
            if lines[i].kind == side || result[i].is_empty() {
                result[i] = styles;
            }
        }
    }
    result
}

pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let (muted, warning) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.warning)
    };
    let Some(path) = view.diff_path() else {
        return div().into_any_element();
    };
    view.code_selection.start_frame();
    let has_history = view.file_origin(path).is_some();
    let is_lfs = view
        .diff_document()
        .is_some_and(|doc| doc.diff.lfs.is_some());
    let header = div()
        .h(zoomed(HEADER_HEIGHT))
        .px(zoomed(12.))
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ellipsis_start()
                .child(path.to_owned()),
        )
        .when(is_lfs, |header| {
            header.child(lfs_mark("diff-lfs-mark".into(), cx))
        })
        .when(has_history && view.file_history().is_none(), |header| {
            let path = path.to_owned();
            header.child(button(
                "diff-history",
                t!("history.open"),
                cx,
                move |view, _, cx| view.open_history(&path, cx),
            ))
        })
        .when(has_history, |header| {
            let path = path.to_owned();
            header.child(button(
                "diff-blame",
                t!("blame.open"),
                cx,
                move |view, window, cx| view.open_blame(&path, window, cx),
            ))
        })
        .child(layout_switch(view.diff_layout(), cx))
        .children(view.diff_find().map(|(current, count)| {
            let text = t!("search.find", current = current + 1, count = count).into_owned();
            div()
                .id("diff-find")
                .test_support()
                .aria_label(text.clone())
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(text)
        }))
        .child(button("diff-prev-hunk", "↑", cx, |view, _, cx| {
            view.step_hunk(-1, cx)
        }))
        .child(button("diff-next-hunk", "↓", cx, |view, _, cx| {
            view.step_hunk(1, cx)
        }))
        .child(button("diff-close", "✕", cx, |view, _, cx| {
            view.close_diff(cx)
        }));

    let body = match view.diff_document() {
        None => div()
            .p_4()
            .text_color(muted)
            .child(t!("status.loading"))
            .into_any_element(),
        Some(doc) if doc.submodule.is_some() => submodule_summary(path, doc, cx),
        Some(DiffDocument {
            diff: FileDiff {
                lfs: Some(sizes), ..
            },
            ..
        }) => lfs_sizes(*sizes, cx),
        Some(doc) if doc.diff.is_binary => div()
            .id("diff-binary")
            .test_support()
            .p_4()
            .text_color(muted)
            .child(t!("diff.binary"))
            .into_any_element(),
        Some(doc) => {
            let layout = view.diff_layout();
            let rows = doc.row_count(layout);
            let sizes = Rc::new(vec![size(px(1.), px(LINE_HEIGHT * view.zoom())); rows]);
            let list = v_virtual_list(
                cx.entity(),
                "diff-lines",
                sizes,
                move |view, range, _, cx| {
                    range
                        .map(|i| match layout {
                            DiffLayout::Unified => render_item(view, i, cx),
                            DiffLayout::Split => render_split_item(view, i, cx),
                        })
                        .collect()
                },
            );
            let entity = cx.weak_entity();
            div()
                .id("diff-code")
                .flex_1()
                .px(zoomed(skin(cx).gutter))
                .flex()
                .flex_col()
                .when(doc.truncated, |d| {
                    d.child(
                        div()
                            .id("diff-truncated")
                            .test_support()
                            .px_2()
                            .text_xs()
                            .text_color(warning)
                            .child(t!("diff.truncated", count = MAX_DIFF_LINES)),
                    )
                })
                .child(scrolling("diff-scroll", list, &view.diff_scroll, px(0.)))
                .context_menu(move |menu, _, cx| code_menu(menu, &entity, cx))
                .into_any_element()
        }
    };

    code_view(div().id("diff-view"), cx)
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&view.diff_focus)
        .font_family(code_font(cx))
        .text_sm()
        .child(header)
        .child(body)
        .children(selection_bar(view, cx))
        .into_any_element()
}

/// The size of a file kept by Git LFS, before and after.
fn lfs_sizes(sizes: LfsSizes, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let shown = |size: Option<u64>| size.map_or("—".to_owned(), size_text);
    let side = |name: Cow<'static, str>, size: Option<u64>| {
        div()
            .text_center()
            .child(div().text_xs().text_color(muted).child(name))
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(shown(size)),
            )
    };
    div()
        .id("diff-lfs")
        .test_support()
        .aria_label(format!("{} → {}", shown(sizes.old), shown(sizes.new)))
        .py(zoomed(48.))
        .flex()
        .items_center()
        .justify_center()
        .gap(zoomed(22.))
        .font_family(cx.theme().font_family.clone())
        .child(side(t!("diff.before"), sizes.old))
        .child(Icon::new(IconName::ArrowRight).text_color(muted))
        .child(side(t!("diff.after"), sizes.new))
        .into_any_element()
}

/// A submodule change: its two commits, then the commits between them.
fn submodule_summary(path: &str, doc: &DiffDocument, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(sub) = &doc.submodule else {
        return div().into_any_element();
    };
    let (muted, added, removed) = (
        cx.theme().muted_foreground,
        rgb_hex(ADDED),
        rgb_hex(REMOVED),
    );
    let short = |id: &Option<CommitId>| {
        id.as_ref()
            .map_or("—".to_owned(), |id| id.short().to_owned())
    };
    let title = format!("{path} : {} → {}", short(&sub.from), short(&sub.to));
    let commit_row = |commit: &fluxio_core::Commit, sign: &'static str, color: Hsla| {
        div()
            .id(ElementId::Name(
                format!("submodule-commit:{}", commit.id).into(),
            ))
            .test_support()
            .aria_label(commit.summary.clone())
            .flex()
            .gap_3()
            .py_1()
            .child(div().flex_none().text_color(color).child(sign))
            .child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(commit.id.short().to_owned()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(commit.summary.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(commit.author.name.clone()),
            )
    };
    let (status, rows): (String, Vec<AnyElement>) = match &sub.log {
        Some(log) => {
            let mut parts = Vec::new();
            if !log.ahead.is_empty() {
                parts.push(t!("submodule.diff.ahead", count = log.ahead.len()).into_owned());
            }
            if !log.behind.is_empty() {
                parts.push(t!("submodule.diff.behind", count = log.behind.len()).into_owned());
            }
            let ahead = log
                .ahead
                .iter()
                .map(|c| commit_row(c, "+", added).into_any_element());
            let behind = log
                .behind
                .iter()
                .map(|c| commit_row(c, "−", removed).into_any_element());
            (parts.join(" · "), ahead.chain(behind).collect())
        }
        None if sub.from.is_none() => (t!("submodule.diff.added").into_owned(), Vec::new()),
        None if sub.to.is_none() => (t!("submodule.diff.removed").into_owned(), Vec::new()),
        None => (t!("submodule.diff.unknown").into_owned(), Vec::new()),
    };
    let opened = path.to_owned();
    div()
        .id("diff-submodule")
        .test_support()
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .id("diff-submodule-title")
                .test_support()
                .aria_label(title.clone())
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .id("diff-submodule-status")
                .test_support()
                .aria_label(status.clone())
                .text_color(muted)
                .child(status),
        )
        .child(div().flex().flex_col().children(rows))
        .child(div().flex().child(button(
            "diff-open-submodule",
            t!("submodule.diff.open"),
            cx,
            move |view, _, cx| view.open_submodule(&opened, cx),
        )))
        .into_any_element()
}

pub(super) fn button(
    id: &'static str,
    text: impl Into<SharedString>,
    cx: &mut Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> impl IntoElement {
    let (idle, hover) = (cx.theme().muted, cx.theme().accent);
    div()
        .id(id)
        .test_support()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .px(zoomed(10.))
        .flex()
        .items_center()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(idle)
        .text_size(zoomed(BUTTON_TEXT))
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(cx.listener(move |view, _, window, cx| action(view, window, cx)))
        .child(text.into())
}

fn render_item(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(doc) = view.diff_document() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let row = div().h(zoomed(LINE_HEIGHT)).w_full().flex().items_center();
    match doc.items[index] {
        DiffItem::Header(h) => {
            let hunk = &doc.diff.hunks[h];
            let text = format!(
                "@@ -{},{} +{},{} @@",
                hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
            );
            row.id(("diff-hunk", h))
                .test_support()
                .aria_label(text.clone())
                .px(zoomed(12.))
                .justify_between()
                .rounded(zoomed(skin(cx).row_radius))
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .child(text)
                .children(hunk_button(view, h, cx))
                .into_any_element()
        }
        DiffItem::Line(h, l) => {
            let line = &doc.diff.hunks[h].lines[l];
            let number = |n: Option<u32>| line_number(n, theme.muted_foreground);
            let selected = view.is_line_selected((h, l));
            let group = SharedString::from(format!("diff-line-{index}"));
            row.relative()
                .group(group.clone())
                .id(("diff-line", index))
                .test_support()
                .aria_label(line.content.clone())
                .map(|row| starts_selection(row, Pane::Unified, cx))
                .map(|row| selectable(row, view, (h, l), line.kind, cx))
                .when_some(line_background(line.kind, selected), |row, bg| row.bg(bg))
                .child(number(line.old_line))
                .child(number(line.new_line))
                .children(line_body(view, doc, (h, l), (Pane::Unified, index), cx))
                .children(margin_button(view, (h, l), line.kind, group, cx))
                .into_any_element()
        }
    }
}

/// Puts a row at the top of the diff; `ScrollStrategy::Top` only scrolls it into view.
pub(super) fn scroll_to_row(handle: &VirtualListScrollHandle, row: usize, zoom: f32) {
    let base = handle.base_handle();
    let x = base.offset().x;
    base.set_offset(point(x, -px(row as f32 * LINE_HEIGHT * zoom)));
}

fn layout_switch(current: DiffLayout, cx: &mut Context<RepoView>) -> impl IntoElement {
    let (idle, active, on_active, hover) = {
        let theme = cx.theme();
        (
            theme.muted,
            theme.primary,
            theme.primary_foreground,
            theme.accent,
        )
    };
    let option = |id: &'static str, layout: DiffLayout, label: SharedString| {
        div()
            .id(id)
            .test_support()
            .aria_label(label.clone())
            .h_full()
            .px(zoomed(10.))
            .flex()
            .items_center()
            .rounded(zoomed(skin(cx).button_radius))
            .cursor_pointer()
            .when(layout == current, |d| d.bg(active).text_color(on_active))
            .when(layout != current, |d| d.hover(move |d| d.bg(hover)))
            .on_click(cx.listener(move |view, _, _, cx| view.set_diff_layout(layout, cx)))
            .child(label)
    };
    div()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .flex()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(idle)
        .text_size(zoomed(BUTTON_TEXT))
        .child(option(
            "diff-layout-unified",
            DiffLayout::Unified,
            t!("diff.unified").into(),
        ))
        .child(option(
            "diff-layout-split",
            DiffLayout::Split,
            t!("diff.split").into(),
        ))
}

/// A selected line stands out from the other changed ones.
fn line_background(kind: LineKind, selected: bool) -> Option<Hsla> {
    kind_background(kind, if selected { 0.6 } else { 0.25 })
}

/// Makes a changed line selectable when it can be staged or unstaged alone.
fn selectable<E: StatefulInteractiveElement + Styled>(
    line: E,
    view: &RepoView,
    position: LinePosition,
    kind: LineKind,
    cx: &Context<RepoView>,
) -> E {
    if kind == LineKind::Context || view.splittable_area().is_none() {
        return line;
    }
    line.cursor_pointer().on_click(
        cx.listener(move |view, event: &ClickEvent, _, cx| view.click_line(position, event, cx)),
    )
}

fn kind_background(kind: LineKind, opacity: f32) -> Option<Hsla> {
    match kind {
        LineKind::Added => Some(rgb_hex(ADDED).opacity(opacity)),
        LineKind::Removed => Some(rgb_hex(REMOVED).opacity(opacity)),
        LineKind::Context => None,
    }
}

pub(super) fn line_number(n: Option<u32>, color: Hsla) -> impl IntoElement {
    div()
        .w(zoomed(NUMBER_WIDTH))
        .flex_none()
        .text_right()
        .pr_2()
        .text_color(color)
        .child(n.map(|n| n.to_string()).unwrap_or_default())
}

/// Mark, text with syntax colors and changed words, then the line-ending notes.
fn line_body(
    view: &RepoView,
    doc: &DiffDocument,
    (h, l): LinePosition,
    (pane, row): (Pane, usize),
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let (muted, found) = (cx.theme().muted_foreground, cx.theme().warning);
    let line = &doc.diff.hunks[h].lines[l];
    let mark = match line.kind {
        LineKind::Added => "+",
        LineKind::Removed => "−",
        LineKind::Context => " ",
    };
    let words = kind_background(line.kind, 0.55).map(|bg| HighlightStyle {
        background_color: Some(bg),
        ..Default::default()
    });
    let highlights: Vec<_> = match words {
        Some(style) => combine_highlights(
            doc.highlights[h][l].clone(),
            doc.words[h][l].iter().map(|range| (range.clone(), style)),
        )
        .collect(),
        None => doc.highlights[h][l].clone(),
    };
    let current = view
        .diff_find()
        .and_then(|(current, _)| doc.finds.get(current));
    let marks = doc.marks.get(h).and_then(|hunk| hunk.get(l));
    let marks = marks.into_iter().flatten().map(|range| {
        let is_current = current.is_some_and(|c| (c.hunk, c.line) == (h, l) && c.range == *range);
        let style = HighlightStyle {
            background_color: Some(found.opacity(if is_current { 1.0 } else { 0.55 })),
            color: Some(gpui_kit::black()),
            ..Default::default()
        };
        (range.clone(), style)
    });
    let highlights: Vec<_> = combine_highlights(highlights, marks).collect();
    let text: SharedString = line.content.clone().into();
    // Both sides of a row keep distinct ids.
    let side = match pane {
        Pane::Old => "-old",
        Pane::New => "-new",
        Pane::Unified | Pane::Blame => "",
    };
    let note_id = |name: &str| ElementId::NamedInteger(format!("{name}{side}").into(), row as u64);
    let mut body = vec![
        div()
            .w(zoomed(14.))
            .flex_none()
            .child(mark)
            .into_any_element(),
        code_text(view, (pane, row), text, highlights, cx),
    ];
    match line.ending {
        LineEnding::None => body.push(
            div()
                .id(note_id("eol-missing"))
                .test_support()
                .px_2()
                .text_xs()
                .text_color(muted)
                .child(t!("diff.no_newline"))
                .into_any_element(),
        ),
        LineEnding::CrLf => body.push(
            div()
                .id(note_id("eol-crlf"))
                .test_support()
                .px_1()
                .text_xs()
                .text_color(muted)
                .child("CRLF")
                .into_any_element(),
        ),
        LineEnding::Lf => {}
    }
    body
}

fn render_split_item(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(doc) = view.diff_document() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let row = div().h(zoomed(LINE_HEIGHT)).w_full().flex().items_center();
    match doc.split_items[index] {
        SplitItem::Header(h) => {
            let hunk = &doc.diff.hunks[h];
            let text = format!(
                "@@ -{},{} +{},{} @@",
                hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
            );
            row.id(("diff-hunk", h))
                .test_support()
                .aria_label(text.clone())
                .px(zoomed(12.))
                .justify_between()
                .rounded(zoomed(skin(cx).row_radius))
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .child(text)
                .children(hunk_button(view, h, cx))
                .into_any_element()
        }
        SplitItem::Pair(h, old, new) => {
            let side = |id: &'static str, line: Option<usize>, new_side: bool| {
                let group = SharedString::from(format!("{id}-{index}"));
                let cell = div()
                    .relative()
                    .group(group.clone())
                    .id((id, index))
                    .test_support()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .overflow_hidden();
                match line {
                    None => cell.bg(theme.muted.opacity(0.5)),
                    Some(l) => {
                        let line = &doc.diff.hunks[h].lines[l];
                        let number = if new_side {
                            line.new_line
                        } else {
                            line.old_line
                        };
                        let pane = if new_side { Pane::New } else { Pane::Old };
                        cell.aria_label(line.content.clone())
                            .map(|cell| starts_selection(cell, pane, cx))
                            .map(|cell| selectable(cell, view, (h, l), line.kind, cx))
                            .when_some(
                                line_background(line.kind, view.is_line_selected((h, l))),
                                |c, bg| c.bg(bg),
                            )
                            .child(line_number(number, theme.muted_foreground))
                            .children(line_body(view, doc, (h, l), (pane, index), cx))
                            .children(margin_button(view, (h, l), line.kind, group, cx))
                    }
                }
            };
            row.child(side("diff-old", old, false))
                .child(div().w(px(1.)).h_full().flex_none().bg(theme.border))
                .child(side("diff-new", new, true))
                .into_any_element()
        }
    }
}
