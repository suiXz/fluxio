use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::Select;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    AnyElement, Context, Entity, KeyDownEvent, SharedString, TestSupportExt, Window, div,
    prelude::*, relative,
};
use rust_i18n::t;

use super::history_search::{SearchProgress, SearchUi, typed_day};
use super::incomplete;
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::i18n::edit_menu;
use crate::model::format::month_of;
use crate::model::search::SearchMode;

const FIELD_HEIGHT: f32 = 26.0;

/// "2/5", or "0 results" when nothing matches.
pub fn count_label(current: Option<usize>, total: usize) -> String {
    match current {
        Some(current) if total > 0 => format!("{}/{total}", current + 1),
        _ => t!("search.no_results").into_owned(),
    }
}

/// The band above the graph: the fields, the filters, then what there is to say of the search.
pub fn render(
    view: &RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    let search = view.search.as_ref()?;
    let (border, background) = (cx.theme().border, cx.theme().popover);
    let bar = div()
        .id("search-bar")
        .test_support()
        .relative()
        .flex_none()
        .w_full()
        .px_2()
        .py_1p5()
        .flex()
        .flex_col()
        .gap_1p5()
        .border_b_1()
        .border_color(border)
        .bg(background)
        .text_sm()
        .child(fields(view, search, cx))
        .when(search.filters_open, |bar| {
            bar.child(filters(search, window, cx))
        })
        .children(notes(search, cx))
        .children(incomplete::warning("search-incomplete", view, cx))
        .children(progress_line(search, cx));
    Some(bar.into_any_element())
}

/// Where to search, the text, the count and the arrows.
fn fields(view: &RepoView, search: &SearchUi, cx: &mut Context<RepoView>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let count = match (search.state.is_active(), search.is_running()) {
        _ if view.search_waits_for_enter(cx) => t!("search.press_enter").into_owned(),
        (false, _) => String::new(),
        (true, true) if search.state.matches.is_empty() => "…".to_owned(),
        (true, _) => count_label(search.state.current, search.state.matches.len()),
    };
    let filter_count = search.wanted(cx).filter_count();
    let filters_label = match filter_count {
        0 => t!("search.filters").into_owned(),
        count => t!("search.filters_set", count = count).into_owned(),
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(modes(search.mode, cx))
        .child(
            div()
                .flex_1()
                .min_w(zoomed(140.))
                // Caught before the input: ↑ and ↓ move between matches, like the arrow buttons.
                .capture_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let delta = match event.keystroke.key.as_str() {
                        "down" => 1,
                        "up" => -1,
                        _ => return,
                    };
                    view.step_search(delta, cx);
                    cx.stop_propagation();
                }))
                .child(
                    Input::new(&search.input)
                        .id("search-input")
                        .small()
                        .context_menu(edit_menu),
                ),
        )
        .when(search.mode == SearchMode::Content, |row| {
            row.child(toggle(
                "search-case",
                "Aa".into(),
                t!("search.ignore_case").into(),
                search.ignore_case,
                cx,
                |view, _, cx| view.toggle_search_case(cx),
            ))
        })
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .child(
                    div()
                        .id("search-count")
                        .test_support()
                        .aria_label(count.clone())
                        .min_w(zoomed(52.))
                        .text_right()
                        .text_xs()
                        .text_color(muted)
                        .child(count),
                )
                .child(step(
                    "search-prev",
                    "↑",
                    t!("search.previous").into(),
                    -1,
                    cx,
                ))
                .child(step("search-next", "↓", t!("search.next").into(), 1, cx)),
        )
        .child(toggle(
            "search-filters",
            filters_label.into(),
            t!("search.filters").into(),
            search.filters_open || filter_count > 0,
            cx,
            |view, window, cx| view.toggle_search_filters(window, cx),
        ))
        .child(
            icon_button("search-close", "✕", t!("search.close").into(), cx)
                .on_click(cx.listener(|view, _, _, cx| view.close_search(cx))),
        )
}

fn modes(current: SearchMode, cx: &mut Context<RepoView>) -> impl IntoElement {
    let (active, hover, muted) = {
        let theme = cx.theme();
        (theme.list_active, theme.list_hover, theme.muted)
    };
    let option = |id: &'static str, mode: SearchMode, name: &str| {
        let label: SharedString = t!(format!("search.mode.{name}")).into_owned().into();
        let help: SharedString = t!(format!("search.mode.{name}_help")).into_owned().into();
        div()
            .id(id)
            .test_support()
            .aria_label(label.clone())
            .aria_selected(mode == current)
            .px_2()
            .py_0p5()
            .rounded(zoomed(skin(cx).row_radius))
            .cursor_pointer()
            .when(mode == current, |d| d.bg(active))
            .when(mode != current, |d| d.hover(move |d| d.bg(hover)))
            .tooltip(tip(help))
            .on_click(
                cx.listener(move |view, _, window, cx| view.set_search_mode(mode, window, cx)),
            )
            .child(label)
    };
    div()
        .flex_none()
        .flex()
        .gap_0p5()
        .p_0p5()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(muted)
        .text_xs()
        .child(option(
            "search-mode-message",
            SearchMode::Message,
            "message",
        ))
        .child(option(
            "search-mode-content",
            SearchMode::Content,
            "content",
        ))
        .child(option("search-mode-file", SearchMode::File, "file"))
}

/// Author, dates, file and branch; they add up.
fn filters(search: &SearchUi, _: &mut Window, cx: &mut Context<RepoView>) -> impl IntoElement {
    let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
    let group = |label: &str, width: f32, field: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(t!(label).into_owned()),
            )
            .child(div().w(zoomed(width)).child(field))
    };
    let day = |id: &'static str, input: &Entity<InputState>, end: bool, cx: &Context<RepoView>| {
        let value = input.read(cx).value();
        let wrong = !value.trim().is_empty() && typed_day(&value, end).is_none();
        div()
            .id(SharedString::from(format!("{id}-field")))
            .test_support()
            .when(wrong, |field| {
                field
                    .aria_label(t!("search.filter.wrong_day"))
                    .rounded(zoomed(skin(cx).row_radius))
                    .border_1()
                    .border_color(danger)
                    .tooltip(tip(t!("search.filter.wrong_day").into()))
            })
            .child(Input::new(input).id(id).small().context_menu(edit_menu))
            .into_any_element()
    };
    let author = Select::new(&search.authors)
        .id("search-author")
        .small()
        .cleanable(true)
        .placeholder(t!("search.filter.anyone"))
        .search_placeholder(t!("search.filter.author_hint"))
        .accessibility_label(t!("search.filter.author"));
    let path = Input::new(&search.path)
        .id("search-path")
        .small()
        .context_menu(edit_menu);
    div()
        .id("search-filter-line")
        .test_support()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_1p5()
        .text_xs()
        .child(group(
            "search.filter.author",
            130.,
            author.into_any_element(),
        ))
        .child(group(
            "search.filter.since",
            112.,
            day("search-since", &search.since, false, cx),
        ))
        .child(group(
            "search.filter.until",
            112.,
            day("search-until", &search.until, true, cx),
        ))
        .when(search.mode != SearchMode::File, |line| {
            line.child(group("search.filter.path", 150., path.into_any_element()))
        })
        .child(toggle(
            "search-branch",
            t!("search.filter.current_branch").into(),
            t!("search.filter.current_branch").into(),
            search.current_branch,
            cx,
            |view, _, cx| view.toggle_search_branch(cx),
        ))
}

/// What the count does not say: how far a search is, why it finds nothing, what is hidden.
fn notes(search: &SearchUi, cx: &mut Context<RepoView>) -> Vec<AnyElement> {
    let found = search.state.total();
    let mut notes = Vec::new();
    let mut say = |id: &'static str, text: String, button: Option<AnyElement>| {
        notes.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    div()
                        .id(id)
                        .test_support()
                        .aria_label(text.clone())
                        .min_w_0()
                        .child(text),
                )
                .children(button)
                .into_any_element(),
        );
    };
    let form = if found == 1 { "one" } else { "other" };
    let count = t!(format!("search.found.{form}"), count = found);
    match &search.progress {
        SearchProgress::Running(_, date) => {
            let text = match date {
                Some(date) => t!("search.running_to", found = count, month = month_of(*date)),
                None => t!("search.running", found = count),
            };
            // Reading the messages is too short to be worth a line.
            if search.state.query.reads_changes() {
                let stop = note_button("search-stop", t!("search.stop").into(), cx)
                    .on_click(cx.listener(|view, _, _, cx| view.stop_search(cx)));
                say(
                    "search-status",
                    text.into_owned(),
                    Some(stop.into_any_element()),
                );
            }
        }
        SearchProgress::Stopped(date) => {
            let text = match date {
                Some(date) => t!("search.stopped_at", found = count, month = month_of(*date)),
                None => t!("search.stopped", found = count),
            };
            say("search-status", text.into_owned(), None);
        }
        SearchProgress::Failed(message) => say(
            "search-status",
            t!("search.failed", error = message).into_owned(),
            None,
        ),
        SearchProgress::PartialClone => {
            let text = t!("search.receive").into();
            let receive = note_button("search-receive", text, cx)
                .on_click(cx.listener(|view, _, _, cx| view.search_with_old_files(cx)));
            say(
                "search-status",
                t!("search.partial_clone").into_owned(),
                Some(receive.into_any_element()),
            );
        }
        SearchProgress::Receiving => {
            let stop = note_button("search-stop", t!("search.stop").into(), cx)
                .on_click(cx.listener(|view, _, _, cx| view.stop_search(cx)));
            say(
                "search-status",
                t!("on_demand.receiving").into_owned(),
                Some(stop.into_any_element()),
            );
        }
        SearchProgress::Done => {
            if search.misses_case() {
                let ignore = note_button("search-case-off", t!("search.ignore_it").into(), cx)
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_search_case(cx)));
                let ignore = Some(ignore.into_any_element());
                say(
                    "search-case-note",
                    t!("search.case_matters").into_owned(),
                    ignore,
                );
            }
        }
    }
    if search.state.hidden > 0 {
        let form = if search.state.hidden == 1 {
            "one"
        } else {
            "other"
        };
        let start = if search.state.matches.is_empty() {
            "only_hidden"
        } else {
            "hidden"
        };
        let text = t!(
            format!("search.{start}.{form}"),
            count = search.state.hidden
        );
        let show = note_button("search-show-hidden", t!("search.show_hidden").into(), cx)
            .on_click(cx.listener(|view, _, _, cx| view.show_all_refs(cx)));
        say(
            "search-hidden",
            text.into_owned(),
            Some(show.into_any_element()),
        );
    }
    notes
}

/// A thin line at the bottom of the bar, as long as what is read.
fn progress_line(search: &SearchUi, cx: &Context<RepoView>) -> Option<AnyElement> {
    let SearchProgress::Running(part, _) = search.progress else {
        return None;
    };
    let line = div()
        .id("search-progress")
        .test_support()
        .aria_label(format!("{:.0} %", part * 100.0))
        .absolute()
        .left_0()
        .bottom_0()
        .h(zoomed(2.))
        .w(relative(part.clamp(0.0, 1.0)))
        .bg(cx.theme().primary);
    Some(line.into_any_element())
}

pub(super) fn tip(
    text: SharedString,
) -> impl Fn(&mut Window, &mut gpui_kit::App) -> gpui_kit::AnyView {
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

fn icon_button(
    id: &'static str,
    text: &'static str,
    label: SharedString,
    cx: &Context<RepoView>,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let hover = cx.theme().list_hover;
    div()
        .id(id)
        .test_support()
        .aria_label(label.clone())
        .flex_none()
        .px_1p5()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .tooltip(tip(label))
        .child(text)
}

fn step(
    id: &'static str,
    text: &'static str,
    label: SharedString,
    delta: isize,
    cx: &Context<RepoView>,
) -> impl IntoElement {
    icon_button(id, text, label, cx)
        .on_click(cx.listener(move |view, _, _, cx| view.step_search(delta, cx)))
}

/// A button that stays lit while it is on.
fn toggle(
    id: &'static str,
    text: SharedString,
    help: SharedString,
    on: bool,
    cx: &Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let (border, active, hover) = (theme.border, theme.list_active, theme.list_hover);
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .aria_selected(on)
        .flex_none()
        .h(zoomed(FIELD_HEIGHT))
        .px_2()
        .flex()
        .items_center()
        .rounded(zoomed(skin(cx).row_radius))
        .border_1()
        .border_color(border)
        .text_xs()
        .cursor_pointer()
        .when(on, |d| d.bg(active))
        .when(!on, |d| d.hover(move |d| d.bg(hover)))
        .when(help != text, |d| d.tooltip(tip(help)))
        .on_click(cx.listener(move |view, _, window, cx| action(view, window, cx)))
        .child(text)
}

fn note_button(
    id: &'static str,
    text: SharedString,
    cx: &Context<RepoView>,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let theme = cx.theme();
    let hover = theme.list_hover;
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .px_2()
        .rounded(zoomed(skin(cx).row_radius))
        .border_1()
        .border_color(theme.border)
        .text_color(theme.foreground)
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .child(text)
}
