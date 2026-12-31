//! Looks for a text in the open diff, or in the open blame, from a bar under its header.

use std::ops::Range;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, HighlightStyle, Subscription, TestSupportExt, Window, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::actions::{NextFile, PreviousFile, Search};
use super::center::Shown;
use super::diff_view::{LINE_HEIGHT, SearchedText, header_button, scroll_to_row};
use super::repo_view::{LINES_ABOVE_FIND, RepoView};
use super::search_bar::{count_label, icon_button, note_button, tip, toggle};
use super::shortcuts::written_for;
use super::signs::Sign;
use super::theme::skin;
use super::{icons, zoomed};
use crate::i18n::edit_menu;
use crate::model::search::find_ranges;

/// The bar, kept while files follow each other.
pub(super) struct FileSearch {
    input: Entity<InputState>,
    /// Upper and lower case differ.
    exact: bool,
    /// Lines of the blame that have the text, and where.
    in_blame: Vec<(usize, Range<usize>)>,
    /// The one shown, in the blame.
    current: usize,
    _typing: Subscription,
}

impl RepoView {
    /// Opens the bar on the text selected in the file, or goes back to it; `false` when no text of a
    /// file is on screen.
    pub(super) fn search_in_file(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.shows_text() {
            return false;
        }
        // Several lines are never found.
        let selected = self.selected_code().filter(|text| !text.contains('\n'));
        if self.file_search.is_none() {
            let hint = t!("file_search.placeholder");
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let typing = cx.subscribe(&input, |view, _, event: &InputEvent, cx| match event {
                InputEvent::Change => view.look_in_file(cx),
                InputEvent::PressEnter { shift, .. } => {
                    view.step_file_find(if *shift { -1 } else { 1 }, cx)
                }
                _ => {}
            });
            self.file_search = Some(FileSearch {
                input,
                exact: false,
                in_blame: Vec::new(),
                current: 0,
                _typing: typing,
            });
        }
        if selected.is_some() {
            // Its color would hide the place that was found.
            self.clear_code_selection(cx);
        }
        // The field takes the keyboard, not the file.
        self.refocus = false;
        if let Some(search) = &self.file_search {
            search.input.update(cx, |input, cx| {
                if let Some(selected) = selected {
                    input.set_value(selected, window, cx);
                }
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        self.look_in_file(cx);
        true
    }

    /// Whether lines of text are on screen: not an image, a submodule or a file kept elsewhere.
    fn shows_text(&self) -> bool {
        match self.center.shown() {
            Shown::Blame => self.blame_line_count() > 0,
            Shown::Diff => self.diff_document().is_some_and(|doc| {
                let is_text = !doc.diff.is_binary && doc.diff.lfs.is_none();
                is_text && doc.submodule.is_none() && self.shown_pictures().is_none()
            }),
            _ => false,
        }
    }

    pub fn is_searching_file(&self) -> bool {
        self.file_search.is_some()
    }

    /// What the bar looks for; none when it is closed or empty.
    pub(super) fn file_searched(&self, cx: &App) -> Option<SearchedText> {
        let search = self.file_search.as_ref()?;
        let text = search.input.read(cx).value().to_string();
        (!text.is_empty()).then_some(SearchedText {
            text,
            ignore_case: !search.exact,
        })
    }

    /// Place shown and how many there are, in the diff or the blame on screen.
    pub fn file_find(&self) -> Option<(usize, usize)> {
        if self.center.blame().is_none() {
            return self.diff_find();
        }
        let search = self.file_search.as_ref()?;
        let count = search.in_blame.len();
        (count > 0).then_some((search.current, count))
    }

    /// Looks for the text again, then shows the first place from the one on screen.
    fn look_in_file(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.center.blame().is_some() {
            let shown = self.file_search.as_ref();
            let shown = shown.and_then(|search| Some(search.in_blame.get(search.current)?.0));
            let y = -self.blame_scroll.base_handle().offset().y;
            let top = (y / px(LINE_HEIGHT * self.zoom())).max(0.) as usize;
            self.look_in_blame(shown.unwrap_or(top), cx);
            return self.show_blame_find(cx);
        }
        let searched = self.file_searched(cx);
        let top = self.line_on_top(cx).map(|(line, _)| line);
        let Some(open) = self.center.diff_mut() else {
            return;
        };
        let shown = open.shown_find().map(|find| (find.hunk, find.line));
        let Some(document) = &mut open.document else {
            return;
        };
        document.look_for(searched.as_ref(), true);
        let find = document.first_find(shown.or(top));
        self.show_find(find, cx);
    }

    /// Marks the text in the blame; the place shown is the first one from a line.
    pub(super) fn look_in_blame(&mut self, from: usize, cx: &App) {
        let searched = self.file_searched(cx);
        let ranges = |line: &str| match &searched {
            Some(searched) => find_ranges(line, &searched.text, searched.ignore_case),
            None => Vec::new(),
        };
        let lines =
            (0..self.blame_line_count()).filter_map(|row| Some((row, self.blame_line(row)?)));
        let places = lines.flat_map(|(row, line)| ranges(line).into_iter().map(move |r| (row, r)));
        let places: Vec<_> = places.collect();
        let next = places.partition_point(|(row, _)| *row < from);
        if let Some(search) = &mut self.file_search {
            search.current = if next < places.len() { next } else { 0 };
            search.in_blame = places;
        }
    }

    fn show_blame_find(&self, _: &mut Context<Self>) {
        let search = self.file_search.as_ref();
        if let Some((row, _)) = search.and_then(|search| search.in_blame.get(search.current)) {
            let row = row.saturating_sub(LINES_ABOVE_FIND);
            scroll_to_row(&self.blame_scroll, row, self.zoom());
        }
    }

    /// Shows the next place (+1) or the previous one (-1); the last one comes before the first.
    pub fn step_file_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some((current, count)) = self.file_find() else {
            return;
        };
        let next = (current as isize + delta).rem_euclid(count as isize) as usize;
        if self.center.blame().is_none() {
            return self.show_find(next, cx);
        }
        if let Some(search) = &mut self.file_search {
            search.current = next;
        }
        self.show_blame_find(cx);
        cx.notify();
    }

    fn toggle_file_case(&mut self, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.file_search {
            search.exact = !search.exact;
            self.look_in_file(cx);
        }
    }

    pub fn close_file_search(&mut self, cx: &mut Context<Self>) {
        self.file_search = None;
        self.mark_diff_again(cx);
        self.refocus = true;
        cx.notify();
    }

    /// Marks in the diff what the bar looks for, or what the history was searched for without it.
    pub(super) fn mark_diff_again(&mut self, cx: &App) {
        let is_open = self.file_search.is_some();
        let typed = self.file_searched(cx);
        if let Some(open) = self.center.diff_mut() {
            open.mark(is_open.then_some(typed));
        }
    }

    /// The bar goes with the file.
    pub(super) fn follow_file_search(&mut self) {
        if !matches!(self.center.shown(), Shown::Diff | Shown::Blame) {
            self.file_search = None;
        }
    }

    /// Where the text is on a line of the blame, and whether it is the place shown.
    pub(super) fn blame_marks(&self, row: usize) -> impl Iterator<Item = (Range<usize>, bool)> {
        let search = self.file_search.as_ref();
        let places = search.map_or(&[][..], |search| &search.in_blame);
        let start = places.partition_point(|(line, _)| *line < row);
        let current = search.map(|search| search.current);
        let places = places.iter().enumerate().skip(start);
        let places = places.take_while(move |(_, (line, _))| *line == row);
        places.map(move |(index, (_, range))| (range.clone(), current == Some(index)))
    }
}

/// A place where the text is; the one shown stands out.
pub(super) fn found_style(is_current: bool, cx: &App) -> HighlightStyle {
    let found = cx.theme().warning;
    HighlightStyle {
        background_color: Some(found.opacity(if is_current { 1.0 } else { 0.55 })),
        color: Some(gpui_kit::black()),
        ..Default::default()
    }
}

/// The button of the header that opens the bar.
pub(super) fn button(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    if !view.shows_text() {
        return None;
    }
    let name = t!("file_search.placeholder");
    let label = match written_for(&Search, cx) {
        Some(keys) => format!("{name}  {keys}"),
        None => name.into_owned(),
    };
    let button = header_button("file-search-open", cx, |view, window, cx| {
        view.search_in_file(window, cx);
    });
    let button = button
        .aria_label(label.clone())
        .px(zoomed(7.))
        .tooltip(tip(label.into()))
        .child(Icon::new(icons::SEARCH).small());
    Some(button.into_any_element())
}

/// The bar under the header of the file, once it is asked for.
pub(super) fn bar(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let search = view.file_search.as_ref()?;
    let theme = cx.theme();
    let (border, background) = (theme.border, theme.popover);
    let (muted, warning) = (theme.muted_foreground, theme.warning);
    let find = view.file_find();
    let is_typed = view.file_searched(cx).is_some();
    let count = match is_typed {
        true => count_label(find.map(|(current, _)| current), find.map_or(0, |f| f.1)),
        false => String::new(),
    };
    let doc = view
        .diff_document()
        .filter(|_| view.center.blame().is_none());
    let is_cut = doc.is_some_and(|doc| doc.truncated);
    let is_folded = is_typed && find.is_none() && doc.is_some_and(|doc| doc.has_hidden_lines());
    let step = |id, sign, label: std::borrow::Cow<'static, str>, delta, cx: &Context<RepoView>| {
        icon_button(id, sign, label.into(), cx)
            .on_click(cx.listener(move |view, _, _, cx| view.step_file_find(delta, cx)))
    };
    let field = div()
        .flex_1()
        .min_w(zoomed(120.))
        // ↑ and ↓ are for the files around it: here they move between the places.
        .on_action(cx.listener(|view, _: &NextFile, _, cx| view.step_file_find(1, cx)))
        .on_action(cx.listener(|view, _: &PreviousFile, _, cx| view.step_file_find(-1, cx)))
        .child(
            Input::new(&search.input)
                .id("file-search-input")
                .small()
                .bordered(false)
                .context_menu(edit_menu),
        );
    let bar = div()
        .id("file-search")
        .test_support()
        .flex_none()
        .mx(zoomed(12.))
        .mb(zoomed(6.))
        .px_2()
        .py_1()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .rounded(zoomed(skin(cx).button_radius))
        .border_1()
        .border_color(border)
        .bg(background)
        // It is not code.
        .font_family(cx.theme().font_family.clone())
        .child(Icon::new(icons::SEARCH).small().text_color(muted))
        .child(field)
        .when(is_cut, |bar| {
            bar.child(
                div()
                    .id("file-search-cut")
                    .test_support()
                    .text_xs()
                    .text_color(warning)
                    .child(t!("file_search.cut")),
            )
        })
        .when(is_folded, |bar| {
            let whole = note_button("file-search-whole", t!("file_search.whole").into(), cx);
            bar.child(whole.on_click(cx.listener(|view, _, _, cx| view.unfold_all(cx))))
        })
        .child(
            div()
                .id("file-search-count")
                .test_support()
                .aria_label(count.clone())
                .flex_none()
                .min_w(zoomed(52.))
                .text_right()
                .text_xs()
                .text_color(muted)
                .child(count),
        )
        .child(toggle(
            "file-search-case",
            "Aa".into(),
            t!("file_search.case").into(),
            search.exact,
            cx,
            |view, _, cx| view.toggle_file_case(cx),
        ))
        .child(step(
            "file-search-prev",
            Sign::Up,
            t!("search.previous"),
            -1,
            cx,
        ))
        .child(step(
            "file-search-next",
            Sign::Down,
            t!("search.next"),
            1,
            cx,
        ))
        .child(
            icon_button(
                "file-search-close",
                Sign::Close,
                t!("search.close").into(),
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.close_file_search(cx))),
        );
    Some(bar.into_any_element())
}
