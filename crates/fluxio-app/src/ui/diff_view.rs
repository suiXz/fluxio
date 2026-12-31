use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use fluxio_core::{
    CommitId, DiffLine, DiffSource, FileDiff, Gap, LfsSizes, LineEnding, LineKind,
    RepositoryReader, SubmoduleLog,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{ActiveTheme, Icon, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, FontWeight, HighlightStyle, Hsla,
    SharedString, TestSupportExt, Window, combine_highlights, div, point, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{ToggleDiffWrap, ToggleWholeFile};
use super::code_selection::{code_menu, code_text, code_view, paint_over, starts_selection};
use super::detail_panel::lfs_mark;
use super::diff_wrap::{self, Wrapped};
use super::file_editor::{changed_bar, edit_switch, file_name, unsaved_bar};
use super::file_search::{self, found_style};
use super::highlight::{LineHighlights, highlight_lines, language_for};
use super::line_staging::{LinePosition, hunk_button, margin_button, selection_bar};
use super::on_demand;
use super::repo_view::RepoView;
use super::signs::Sign;
use super::switch::switch;
use super::theme::{code_font, rgb_hex, skin};
use super::{diff_display, image_diff, scrolling, zoomed};
use crate::model::diff_rows::{changed_words, pair_lines};
use crate::model::format::size_text;
use crate::model::search::find_ranges;
use crate::model::text_selection::Pane;
use crate::pictures::{Pictures, is_image, is_svg};
use crate::settings::DiffLayout;

/// Diffs longer than this are cut, to keep the window responsive.
pub const MAX_DIFF_LINES: usize = 20_000;
/// Longer diffs are shown without syntax colors, to appear at once.
pub const MAX_HIGHLIGHTED_LINES: usize = 5_000;
pub(super) const LINE_HEIGHT: f32 = 20.0;
/// Bar above a diff or a blame: the file, then the buttons.
pub(super) const HEADER_HEIGHT: f32 = 48.0;
pub(super) const BUTTON_HEIGHT: f32 = 26.0;
pub(super) const BUTTON_TEXT: f32 = 12.0;
const SIGN_BUTTON_WIDTH: f32 = 32.0;
/// Right of the list that its scrollbar covers, in pixels at any zoom.
pub(super) const SCROLLBAR: f32 = 16.0;
pub(super) const NUMBER_WIDTH: f32 = 44.0;
pub(super) const MARK_WIDTH: f32 = 14.0;
/// Said after a line that ends as on Windows.
pub(super) const CRLF: &str = "CRLF";
const ADDED: u32 = 0x2EA043;
const REMOVED: u32 = 0xF85149;

/// One row of the diff list: a hunk header or a line of a hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffItem {
    Header(usize),
    Line(usize, usize),
    /// The lines hidden after the last hunk.
    End,
}

/// One row of the side-by-side list: a hunk header, or an old and a new line of a hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitItem {
    Header(usize),
    Pair(usize, Option<usize>, Option<usize>),
    End,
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

/// The unchanged lines shown between the hunks: all of them, or those of some gaps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unfolded {
    pub whole: bool,
    pub gaps: BTreeSet<usize>,
}

impl Unfolded {
    fn has(&self, gap: usize) -> bool {
        self.whole || self.gaps.contains(&gap)
    }
}

/// A file diff prepared for display: flat rows, highlights and hunk positions.
///
/// Lines are found by block, then by place in the block: the hunks first, then the gaps, whose
/// block is empty while they are folded.
pub struct DiffDocument {
    /// Set when the file is a submodule: shown as commits, not lines.
    pub submodule: Option<SubmoduleDiff>,
    /// Set when the file is an image: both its versions.
    pub pictures: Option<Pictures>,
    pub diff: FileDiff,
    pub unfolded: Unfolded,
    /// Lines of each gap, none while it is folded.
    gap_lines: Vec<Vec<DiffLine>>,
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
    /// Rows of several heights, once the lines are wrapped.
    pub(super) wrapped: RefCell<Option<Wrapped>>,
    /// Syntax colors were chosen for a dark background.
    pub dark: bool,
}

impl DiffDocument {
    pub fn new(diff: FileDiff, dark: bool) -> Self {
        Self::unfolded(diff, dark, Unfolded::default())
    }

    /// Built off the UI thread: highlighting a long file takes time.
    pub fn unfolded(diff: FileDiff, dark: bool, unfolded: Unfolded) -> Self {
        let gap_lines: Vec<Vec<DiffLine>> = (diff.gaps.iter().enumerate())
            .map(|(gap, hidden)| match unfolded.has(gap) {
                true => hidden.lines(),
                false => Vec::new(),
            })
            .collect();
        let blocks: Vec<&[DiffLine]> = (diff.hunks.iter().map(|hunk| &hunk.lines))
            .chain(&gap_lines)
            .map(Vec::as_slice)
            .collect();
        let hunk_count = diff.hunks.len();
        let folded = |gap: usize| {
            let hidden = diff.gaps.get(gap).is_some_and(|gap| !gap.text.is_empty());
            hidden && !unfolded.has(gap)
        };

        let mut items = Rows::default();
        let mut split_items = Rows::default();
        let pairs: Vec<_> = blocks.iter().map(|lines| pair_lines(lines)).collect();
        let lines = |block: usize| {
            let lines = 0..blocks.get(block).map_or(0, |lines| lines.len());
            lines.map(move |line| DiffItem::Line(block, line))
        };
        let sides = |block: usize| {
            let pairs = pairs.get(block).into_iter().flatten();
            pairs.map(move |&(old, new)| SplitItem::Pair(block, old, new))
        };
        for hunk in 0..hunk_count {
            items.extend(lines(hunk_count + hunk));
            items.start_hunk(DiffItem::Header(hunk));
            items.extend(lines(hunk));
            split_items.extend(sides(hunk_count + hunk));
            split_items.start_hunk(SplitItem::Header(hunk));
            split_items.extend(sides(hunk));
        }
        let end = folded(hunk_count);
        items.extend(lines(hunk_count * 2));
        items.extend(end.then_some(DiffItem::End));
        split_items.extend(sides(hunk_count * 2));
        split_items.extend(end.then_some(SplitItem::End));

        let total: usize = blocks.iter().map(|lines| lines.len()).sum();
        let small = total <= MAX_HIGHLIGHTED_LINES;
        let words = blocks
            .iter()
            .zip(&pairs)
            .map(|(lines, rows)| {
                let mut words = vec![Vec::new(); lines.len()];
                for &(old, new) in rows.iter().filter(|_| small) {
                    if let (Some(o), Some(n)) = (old, new)
                        && lines[o].kind == LineKind::Removed
                    {
                        (words[o], words[n]) = changed_words(&lines[o].content, &lines[n].content);
                    }
                }
                words
            })
            .collect();
        let mut highlights: Vec<_> = (blocks.iter())
            .map(|lines| vec![Vec::new(); lines.len()])
            .collect();
        if let Some(language) = language_for(&diff.path).filter(|_| small) {
            for run in runs(hunk_count, folded) {
                let run: Vec<usize> = run.into_iter().filter(|&b| b < blocks.len()).collect();
                let lines: Vec<&DiffLine> = run.iter().flat_map(|&b| blocks[b]).collect();
                let mut colored = highlight_run(language, &lines, dark).into_iter();
                for block in run {
                    highlights[block] = colored.by_ref().take(blocks[block].len()).collect();
                }
            }
        }
        Self {
            submodule: None,
            pictures: None,
            truncated: items.truncated || split_items.truncated,
            items: items.rows,
            split_items: split_items.rows,
            hunk_rows: items.hunks,
            split_hunk_rows: split_items.hunks,
            highlights,
            words,
            finds: Vec::new(),
            marks: Vec::new(),
            wrapped: RefCell::default(),
            diff,
            unfolded,
            gap_lines,
            dark,
        }
    }

    /// Every block of lines: the hunks, then the gaps.
    fn blocks(&self) -> impl Iterator<Item = &Vec<DiffLine>> {
        let hunks = self.diff.hunks.iter().map(|hunk| &hunk.lines);
        hunks.chain(&self.gap_lines)
    }

    /// A line of a hunk, or of a gap that is shown.
    pub fn line(&self, (block, line): LinePosition) -> Option<&DiffLine> {
        let lines = match self.diff.hunks.get(block) {
            Some(hunk) => &hunk.lines,
            None => self.gap_lines.get(block - self.diff.hunks.len())?,
        };
        lines.get(line)
    }

    /// Lines that a click on the bar of a hunk shows above it; the last gap is after the hunks.
    fn hidden_lines(&self, gap: usize) -> usize {
        match self.unfolded.has(gap) {
            true => 0,
            false => self.diff.gaps.get(gap).map_or(0, Gap::line_count),
        }
    }

    /// Looks for the searched text: marked on every line, stepped through on the changed ones.
    pub fn with_finds(mut self, searched: Option<&SearchedText>) -> Self {
        self.look_for(searched, false);
        self
    }

    /// The same in place of what was looked for before; `everywhere` also steps through the lines
    /// that did not change.
    pub fn look_for(&mut self, searched: Option<&SearchedText>, everywhere: bool) {
        self.finds.clear();
        self.marks.clear();
        let Some(searched) = searched else {
            return;
        };
        let ranges =
            |line: &DiffLine| find_ranges(&line.content, &searched.text, searched.ignore_case);
        self.marks = (self.blocks())
            .map(|lines| lines.iter().map(ranges).collect())
            .collect();
        for item in &self.items {
            let DiffItem::Line(hunk, line) = *item else {
                continue;
            };
            let steps = |line: &DiffLine| everywhere || line.kind != LineKind::Context;
            if self.line((hunk, line)).is_some_and(steps) {
                let ranges = self.marks[hunk][line].iter().cloned();
                self.finds
                    .extend(ranges.map(|range| Find { hunk, line, range }));
            }
        }
    }

    /// The first place from a line, or from the start.
    pub(super) fn first_find(&self, from: Option<LinePosition>) -> usize {
        let from = from.map(|(hunk, line)| DiffItem::Line(hunk, line));
        let mut places = self.finds.iter().enumerate();
        let mut next = places.next();
        let mut is_after = from.is_none();
        for item in &self.items {
            let Some((index, find)) = next else {
                break;
            };
            is_after |= from == Some(*item);
            if *item != DiffItem::Line(find.hunk, find.line) {
                continue;
            }
            if is_after {
                return index;
            }
            next = places.find(|(_, other)| (other.hunk, other.line) != (find.hunk, find.line));
        }
        0
    }

    /// Whether a click on a bar would show more lines.
    pub(super) fn has_hidden_lines(&self) -> bool {
        (0..self.diff.gaps.len()).any(|gap| self.hidden_lines(gap) > 0)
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
                SplitItem::Header(_) | SplitItem::End => false,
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

    /// Reads the versions of an image; those already drawn are taken from `known` when they are the
    /// same. `any_size` draws even the ones that Fluxio asks about first.
    pub fn with_pictures(
        mut self,
        reader: &dyn RepositoryReader,
        source: &DiffSource,
        any_size: bool,
        known: Option<Pictures>,
    ) -> Self {
        let path = &self.diff.path;
        let is_drawn = self.diff.is_binary || is_svg(path);
        if is_drawn && is_image(path) && self.submodule.is_none() {
            let versions = reader.file_versions(source, path).ok();
            self.pictures =
                versions.and_then(|v| Pictures::read(path, v, any_size, known.as_ref()));
        }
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

/// Rows of a layout, up to the limit, and where each hunk starts.
struct Rows<T> {
    rows: Vec<T>,
    hunks: Vec<usize>,
    truncated: bool,
}

impl<T> Default for Rows<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            hunks: Vec::new(),
            truncated: false,
        }
    }
}

impl<T> Rows<T> {
    fn extend(&mut self, rows: impl IntoIterator<Item = T>) {
        let mut rows = rows.into_iter();
        let room = MAX_DIFF_LINES.saturating_sub(self.rows.len());
        self.rows.extend(rows.by_ref().take(room));
        self.truncated |= rows.next().is_some();
    }

    fn start_hunk(&mut self, header: T) {
        if self.rows.len() < MAX_DIFF_LINES {
            self.hunks.push(self.rows.len());
        }
        self.extend([header]);
    }
}

/// Blocks that follow each other without a folded gap, to color a comment that runs over several.
fn runs(hunk_count: usize, folded: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut runs = vec![Vec::new()];
    for gap in 0..=hunk_count {
        if folded(gap) {
            runs.push(Vec::new());
        }
        let blocks = [Some(hunk_count + gap), (gap < hunk_count).then_some(gap)];
        if let Some(run) = runs.last_mut() {
            run.extend(blocks.into_iter().flatten());
        }
    }
    runs
}

/// Highlights the old side (context and removed lines) and the new side separately.
fn highlight_run(language: &str, lines: &[&DiffLine], dark: bool) -> Vec<LineHighlights> {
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
    let has_pictures = view.shown_pictures().is_some();
    // The bar says it, once it is open.
    let find = view.diff_find().filter(|_| !view.is_searching_file());
    let is_lfs = view
        .diff_document()
        .is_some_and(|doc| doc.diff.lfs.is_some());
    let header = div()
        .h(zoomed(HEADER_HEIGHT))
        .px(zoomed(12.))
        .flex()
        .items_center()
        .gap_2()
        .child(file_name(view, path, cx))
        .children(edit_switch(view, cx))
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
        .when(has_history && !has_pictures, |header| {
            let path = path.to_owned();
            header.child(button(
                "diff-blame",
                t!("blame.open"),
                cx,
                move |view, window, cx| view.open_blame(&path, window, cx),
            ))
        })
        .children(image_diff::switches(view, cx))
        .when(!has_pictures, |header| {
            header
                .child(layout_switch(view.diff_layout(), cx))
                .children(find.map(|(current, count)| {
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
                .children(file_search::button(view, cx))
                .child(diff_display::menu_button(view, cx))
                .child(header_sign(
                    "diff-prev-hunk",
                    Sign::Up,
                    t!("diff.previous_hunk"),
                    cx,
                    |view, _, cx| view.step_hunk(-1, cx),
                ))
                .child(header_sign(
                    "diff-next-hunk",
                    Sign::Down,
                    t!("diff.next_hunk"),
                    cx,
                    |view, _, cx| view.step_hunk(1, cx),
                ))
        })
        .child(header_sign(
            "diff-close",
            Sign::Close,
            t!("branch.close"),
            cx,
            |view, _, cx| {
                view.leave_file(cx);
            },
        ));

    let body = match view.diff_document() {
        None => on_demand::waiting(view, view.diff_problem(), RepoView::load_diff, cx),
        Some(doc) if doc.submodule.is_some() => submodule_summary(path, doc, cx),
        Some(DiffDocument {
            pictures: Some(pictures),
            ..
        }) if has_pictures => image_diff::render(view, pictures, cx),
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
            view.measure_diff(cx);
            let sizes = match &*doc.wrapped.borrow() {
                Some(wrapped) => wrapped.sizes(),
                None => vec![size(px(1.), px(LINE_HEIGHT * view.zoom())); rows],
            };
            let list = v_virtual_list(
                cx.entity(),
                "diff-lines",
                Rc::new(sizes),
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
                .children(diff_wrap::follow_width(view, cx))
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
        .on_action(cx.listener(|view, _: &ToggleDiffWrap, _, cx| view.toggle_diff_wrap(cx)))
        .on_action(cx.listener(|view, _: &ToggleWholeFile, _, cx| view.toggle_whole_file(cx)))
        .font_family(code_font(cx))
        .text_sm()
        .child(header)
        .children(file_search::bar(view, cx))
        .children(changed_bar(view, cx))
        .children(unsaved_bar(view, cx))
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
    header_button(id, cx, action)
        .px(zoomed(10.))
        .child(text.into())
}

/// A button of the header that only has a sign; its label says what it does.
pub(super) fn header_sign(
    id: &'static str,
    sign: Sign,
    label: impl Into<SharedString>,
    cx: &mut Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> impl IntoElement {
    header_button(id, cx, action)
        .aria_label(label.into())
        .w(zoomed(SIGN_BUTTON_WIDTH))
        .child(sign)
}

pub(super) fn header_button(
    id: &'static str,
    cx: &mut Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    let (idle, hover) = (cx.theme().muted, cx.theme().accent);
    div()
        .id(id)
        .test_support()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(idle)
        .text_size(zoomed(BUTTON_TEXT))
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(cx.listener(move |view, _, window, cx| action(view, window, cx)))
}

/// Bar above a hunk: its place, what can be done with it, and the way to see the lines before it.
/// The one after the last hunk only shows the lines that follow.
fn bar(view: &RepoView, doc: &DiffDocument, h: usize, cx: &Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let bar = div()
        .h(zoomed(LINE_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .pl(zoomed(12.))
        .pr(px(SCROLLBAR))
        .gap(zoomed(12.))
        .rounded(zoomed(skin(cx).row_radius))
        .bg(theme.muted)
        .text_color(theme.muted_foreground)
        .children(diff_display::unfold_button(h, doc.hidden_lines(h), cx));
    let Some(hunk) = doc.diff.hunks.get(h) else {
        return bar.into_any_element();
    };
    let text = format!(
        "@@ -{},{} +{},{} @@",
        hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
    );
    bar.id(("diff-hunk", h))
        .test_support()
        .aria_label(text.clone())
        .child(div().flex_1().min_w_0().truncate().child(text))
        .children(hunk_button(view, h, cx))
        .into_any_element()
}

fn render_item(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(doc) = view.diff_document() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let row = div()
        .h(px(doc.row_height(index, view.zoom())))
        .line_height(px(LINE_HEIGHT * view.zoom()))
        .w_full()
        .flex();
    match doc.items[index] {
        DiffItem::Header(h) => bar(view, doc, h, cx),
        DiffItem::End => bar(view, doc, doc.diff.hunks.len(), cx),
        DiffItem::Line(h, l) => {
            let Some(line) = doc.line((h, l)) else {
                return row.into_any_element();
            };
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
    let options = [
        (
            "diff-layout-unified",
            DiffLayout::Unified,
            t!("diff.unified").into(),
        ),
        (
            "diff-layout-split",
            DiffLayout::Split,
            t!("diff.split").into(),
        ),
    ];
    switch(options, current, RepoView::set_diff_layout, cx)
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
    let muted = cx.theme().muted_foreground;
    let Some(line) = doc.line((h, l)) else {
        return Vec::new();
    };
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
        (range.clone(), found_style(is_current, cx))
    });
    let highlights = paint_over(highlights, marks);
    let text: SharedString = line.content.clone().into();
    // Both sides of a row keep distinct ids.
    let side = match pane {
        Pane::Old => "-old",
        Pane::New => "-new",
        Pane::Unified | Pane::Blame => "",
    };
    let folds = (doc.wrapped.borrow().as_ref()).map(|wrapped| wrapped.folds(line, cx));
    let note_id = |name: &str| ElementId::NamedInteger(format!("{name}{side}").into(), row as u64);
    let mut body = vec![
        div()
            .w(zoomed(MARK_WIDTH))
            .flex_none()
            .child(mark)
            .into_any_element(),
        code_text(view, (pane, row), text, highlights, folds, cx),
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
                .child(CRLF)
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
    let row = div()
        .h(px(doc.row_height(index, view.zoom())))
        .line_height(px(LINE_HEIGHT * view.zoom()))
        .w_full()
        .flex();
    match doc.split_items[index] {
        SplitItem::Header(h) => bar(view, doc, h, cx),
        SplitItem::End => bar(view, doc, doc.diff.hunks.len(), cx),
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
                    .overflow_hidden();
                match line.and_then(|l| Some((l, doc.line((h, l))?))) {
                    None => cell.bg(theme.muted.opacity(0.5)),
                    Some((l, line)) => {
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
