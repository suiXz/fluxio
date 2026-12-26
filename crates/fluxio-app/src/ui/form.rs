//! Pieces of the settings and of the first launch: rows in a box, and what is on their right.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::{
    AnyElement, App, Div, ElementId, FontWeight, SharedString, TestSupportExt, Window, div,
    prelude::*, relative,
};

use super::theme::skin;
use super::zoomed;

/// Rows that go together.
pub fn rows(rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let border = cx.theme().border;
    let rows = rows.into_iter().enumerate().map(|(i, row)| {
        div()
            .when(i > 0, |line| line.border_t_1().border_color(border))
            .child(row)
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(zoomed(skin(cx).card_radius))
        .bg(cx.theme().foreground.opacity(0.045))
        .children(rows)
}

/// How far something has come, from 0 to 1.
pub fn gauge(part: f32, cx: &App) -> Div {
    let (track, bar) = (cx.theme().muted, cx.theme().primary);
    let done = div().h_full().w(relative(part)).rounded_full().bg(bar);
    div()
        .h(zoomed(6.))
        .w_full()
        .rounded_full()
        .bg(track)
        .child(done)
}

/// What a setting is, and the control that changes it.
pub fn row(
    title: impl Into<SharedString>,
    note: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .min_h(zoomed(58.))
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_6()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
                .children(note.map(|note| div().text_xs().text_color(muted).child(note))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// What a click does, given the position of the choice.
pub type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One entry of a row of choices, all visible.
pub struct Choice {
    pub id: ElementId,
    pub name: SharedString,
    pub selected: bool,
    /// Cannot be chosen here.
    pub off: bool,
    pub choose: Choose,
}

/// A few choices side by side; each is given its position when it is clicked.
pub fn choices(choices: impl IntoIterator<Item = Choice>, cx: &App) -> Div {
    let theme = cx.theme();
    let (active, hover) = (theme.secondary_active, theme.list_hover);
    let radius = skin(cx).row_radius;
    let choices = choices.into_iter().enumerate().map(|(i, choice)| {
        let Choice {
            id,
            name,
            selected,
            off,
            choose,
        } = choice;
        div()
            .id(id)
            .test_support()
            .aria_label(marked(&name, selected))
            .px_3()
            .py_1()
            .rounded(zoomed(radius))
            .map(|entry| match selected {
                true => entry.bg(active),
                false => entry,
            })
            .map(|entry| match off {
                true => entry.opacity(0.5),
                false => entry
                    .cursor_pointer()
                    .when(!selected, |entry| entry.hover(move |d| d.bg(hover)))
                    .on_click(move |_, window, cx| choose(i, window, cx)),
            })
            .child(name)
    });
    div()
        .flex()
        .gap_1()
        .p_1()
        .rounded(zoomed(radius + 4.))
        .bg(theme.muted)
        .children(choices)
}

/// The name of an entry, marked when it is the current choice.
pub fn marked(name: &str, selected: bool) -> String {
    match selected {
        true => format!("{name} ✓"),
        false => name.to_owned(),
    }
}

/// One entry of a menu of choices.
#[derive(Clone)]
pub struct Entry {
    pub key: SharedString,
    pub name: SharedString,
}

/// The current choice, and a menu of the others.
pub fn select(
    id: &'static str,
    current: impl Into<SharedString>,
    entries: Vec<Entry>,
    choose: impl Fn(&str, &mut App) + Clone + 'static,
) -> AnyElement {
    let current = current.into();
    let button = Button::new((id, 0usize))
        .label(current.clone())
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            entries.iter().fold(menu, |menu, entry| {
                let (choose, key) = (choose.clone(), entry.key.clone());
                menu.item(
                    PopupMenuItem::new(entry.name.clone())
                        .on_click(move |_, _, cx| choose(&key, cx)),
                )
            })
        });
    div()
        .id(id)
        .test_support()
        .aria_label(current)
        .child(button)
        .into_any_element()
}

pub fn switch(
    id: &'static str,
    on: bool,
    change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .aria_label(if on { "on" } else { "off" })
        .child(
            Switch::new((id, 0usize))
                .checked(on)
                .on_change(move |on, window, cx| change(*on, window, cx)),
        )
        .into_any_element()
}

/// A button that cannot be used for now.
pub fn button_off(id: &'static str, name: impl Into<SharedString>) -> AnyElement {
    let button = Button::new("button").label(name).disabled(true);
    div().id(id).child(button).into_any_element()
}

pub fn button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = name.into();
    div()
        .id(id)
        .test_support()
        .aria_label(name.clone())
        .child(
            Button::new("button")
                .label(name)
                .on_click(move |_, window, cx| click(window, cx)),
        )
        .into_any_element()
}
