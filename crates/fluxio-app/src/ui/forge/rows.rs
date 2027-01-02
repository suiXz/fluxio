//! The pull requests in the left panel, and their sign on the labels of the graph.

use fluxio_core::CheckState;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Hsla, TestSupportExt, WeakEntity, div,
    prelude::*,
};
use rust_i18n::t;

use super::explain;
use super::sign_in::place;
use crate::model::ref_tree::PullNote;
use crate::settings::{Settings, change_settings, settings_dir};
use crate::ui::refs_panel::line;
use crate::ui::repo_view::RepoView;
use crate::ui::signs::Sign;
use crate::ui::theme::selection;
use crate::ui::{icons, shell, zoomed};

/// What the checks say, in words.
pub(super) fn state_text(state: CheckState) -> String {
    match state {
        CheckState::Passed => t!("forge.checks.passed"),
        CheckState::Running => t!("forge.checks.running"),
        CheckState::Failed => t!("forge.checks.failed"),
        CheckState::Nothing => t!("forge.checks.nothing"),
        CheckState::Hidden => t!("forge.checks.hidden"),
    }
    .into_owned()
}

pub(super) fn state_color(state: CheckState, cx: &App) -> Hsla {
    let theme = cx.theme();
    match state {
        CheckState::Passed => theme.success,
        CheckState::Running => theme.warning,
        CheckState::Failed => theme.danger,
        CheckState::Nothing | CheckState::Hidden => shell::quiet_text(cx),
    }
}

/// The sign of a state; nothing when there is nothing to say.
pub(super) fn state_sign(state: Option<CheckState>, color: Hsla) -> Option<AnyElement> {
    let sign = match state? {
        CheckState::Passed => Sign::Check.into_any_element(),
        CheckState::Failed => Sign::Close.into_any_element(),
        CheckState::Running => div()
            .size(zoomed(7.))
            .rounded_full()
            .bg(color)
            .into_any_element(),
        CheckState::Nothing | CheckState::Hidden => return None,
    };
    let sign = div().flex_none().text_color(color).child(sign);
    Some(sign.into_any_element())
}

/// A pull request: the state of its checks, its number, then its title.
pub(in crate::ui) fn pull_row(
    view: &RepoView,
    number: u64,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let pull = view.pulls.get(number)?;
    let state = view.pulls.state(pull);
    let quiet = shell::quiet_text(cx);
    let color = state.map_or(quiet, |state| state_color(state, cx));
    let text = view.pulls.number(number);
    let is_selected = view.pulls.selected == Some(number);
    let mut tip = vec![format!("{text} {}", pull.title), pull.author.clone()];
    if pull.is_draft {
        tip.push(t!("forge.pull.draft").into_owned());
    }
    tip.extend(state.map(state_text));
    let tip = tip.join("\n");
    let page = pull.page.clone();
    let row = line(ElementId::Name(format!("pull:{number}").into()), 1, cx)
        .test_support()
        .aria_label(tip.clone())
        .when(is_selected, |row| row.bg(selection(cx)))
        .when(pull.is_draft, |row| row.text_color(quiet))
        .on_click(cx.listener(move |view, _, window, cx| view.select_pull(number, window, cx)))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(
            div()
                .w(zoomed(14.))
                .flex_none()
                .flex()
                .justify_center()
                .children(state_sign(state, color)),
        )
        .child(div().flex_none().text_color(quiet).child(text))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(pull.title.clone()),
        )
        .context_menu(move |menu, _, _| page_entries(menu, page.clone()));
    Some(row.into_any_element())
}

/// Entries about a page of the service.
fn page_entries(menu: PopupMenu, page: String) -> PopupMenu {
    let copied = page.clone();
    menu.item(
        PopupMenuItem::new(t!("forge.open_page")).on_click(move |_, _, cx| cx.open_url(&page)),
    )
    .item(
        PopupMenuItem::new(t!("forge.copy_link")).on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        }),
    )
}

/// Entries of the title of the section.
pub(in crate::ui) fn section_menu(
    menu: PopupMenu,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let page = view.upgrade().and_then(|view| view.read(cx).pulls.page());
    let view = view.clone();
    let menu = menu.item(
        PopupMenuItem::new(t!("forge.refresh")).on_click(move |_, _, cx| {
            let _ = view.update(cx, |view, cx| view.reload_pulls(cx));
        }),
    );
    match page {
        Some(page) => page_entries(menu, page),
        None => menu,
    }
}

/// What the section says in place of the pull requests, or under them.
pub(in crate::ui) fn note_row(
    view: &RepoView,
    note: PullNote,
    cx: &Context<RepoView>,
) -> AnyElement {
    let quiet = shell::quiet_text(cx);
    let row = |id: &'static str, text: String, color: Hsla| {
        let tip = text.clone();
        line(id.into(), 1, cx)
            .test_support()
            .aria_label(text.clone())
            .text_color(color)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(div().min_w_0().truncate().child(first_line(&text)))
    };
    match note {
        PullNote::SignIn => sign_in_row(view, cx),
        PullNote::Reading => {
            row("pulls-reading", t!("forge.reading").into_owned(), quiet).into_any_element()
        }
        PullNote::Nothing => {
            row("pulls-none", t!("forge.nothing").into_owned(), quiet).into_any_element()
        }
        PullNote::More => {
            let page = view.pulls.page().unwrap_or_default();
            row("pulls-more", t!("forge.more").into_owned(), cx.theme().link)
                .on_click(move |_, _, cx| cx.open_url(&page))
                .into_any_element()
        }
        PullNote::Failed => {
            let failure = view.pulls.failure.as_ref();
            let refused = matches!(failure, Some(fluxio_core::ForgeError::SignIn));
            let why = failure.map(explain).unwrap_or_default();
            row("pulls-failed", why, cx.theme().danger)
                .on_click(cx.listener(move |view, _, window, cx| match refused {
                    true => view.sign_in(window, cx),
                    false => view.reload_pulls(cx),
                }))
                .into_any_element()
        }
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

fn sign_in_row(view: &RepoView, cx: &Context<RepoView>) -> AnyElement {
    let server = view.pulls.server().unwrap_or_default();
    let text = t!("forge.sign_in.title", name = place(&server)).into_owned();
    let tip = t!("forge.sign_in.why").into_owned();
    line("pulls-sign-in".into(), 1, cx)
        .test_support()
        .aria_label(text.clone())
        .text_color(cx.theme().link)
        .on_click(cx.listener(|view, _, window, cx| view.sign_in(window, cx)))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(icons::KEY).small())
        .child(div().min_w_0().truncate().child(text))
        .context_menu({
            let view = cx.entity().downgrade();
            move |menu, _, _| {
                let (server, view) = (server.clone(), view.clone());
                let hide = PopupMenuItem::new(t!("forge.sign_in.hide"));
                menu.item(hide.on_click(move |_, _, cx| {
                    let hidden = server.clone();
                    let folder = settings_dir(cx);
                    let change = |settings: &mut Settings| {
                        settings.hidden_sign_ins.insert(hidden);
                    };
                    change_settings(&folder, change, cx);
                    let _ = view.update(cx, |view, cx| view.pulls_changed(cx));
                }))
            }
        })
        .into_any_element()
}

/// The number of the pull request of a branch and its state, after the name of the branch.
pub(in crate::ui) fn label_mark(
    view: &RepoView,
    branch: &str,
    row: usize,
    ink: Hsla,
) -> Option<(AnyElement, String)> {
    let (pull, is_behind) = view.pull_mark(branch)?;
    let state = view.pulls.state(pull);
    let sign = match is_behind {
        true => Some(Sign::Down.into_any_element()),
        false => state_sign(state, ink),
    };
    let number = view.pulls.number(pull.number);
    let said = match is_behind {
        true => Some(t!("forge.pull.behind").into_owned()),
        false => state.map(state_text),
    };
    let lines = [Some(format!("{number} {}", pull.title)), said];
    let tip = lines.into_iter().flatten().collect::<Vec<_>>().join("\n");
    let mark = div()
        .id(("label-pull", row))
        .test_support()
        .aria_label(tip.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap_0p5()
        .when(pull.is_draft, |mark| mark.opacity(0.6))
        .child(number)
        .children(sign);
    Some((mark.into_any_element(), tip))
}
