//! What says that a version is there without asking anything: a pill beside the tabs, and a message
//! once it is installed.

use fluxio_update::Version;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, SharedString, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, button, buttons};
use super::theme::skin;
use super::update_card::failure_title;
use super::workspace::Workspace;
use super::{icons, shell, zoomed};
use crate::updates::{Step, last_check_text, page_of, updates};

const HEIGHT: f32 = 26.0;
const WIDTH: f32 = 300.0;

/// Shown as long as there is a version to install.
pub(super) fn pill(cx: &Context<Workspace>) -> Option<AnyElement> {
    let updates = updates(cx)?;
    let updates = updates.read(cx);
    let (text, is_ready): (SharedString, bool) = match updates.step() {
        Step::Found(release, _) => (format!("Fluxio {}", release.version).into(), false),
        Step::Downloading(release, done) => {
            let percent = done * 100 / updates.size(release).max(1);
            (t!("clone.percent", percent = percent).into(), false)
        }
        Step::Ready(release, _) => {
            let text = t!("update.pill_ready", version = release.version);
            (text.into(), true)
        }
        _ => return None,
    };
    let (theme, header) = (cx.theme(), shell::header(cx));
    let (fill, ink) = match is_ready {
        true => (theme.primary, theme.primary_foreground),
        false => (header.active, header.ink),
    };
    let pill = div()
        .id("update-pill")
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .h(zoomed(HEIGHT))
        .mr(zoomed(skin(cx).gutter))
        .px_3()
        .flex()
        .items_center()
        .gap_1p5()
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(zoomed(skin(cx).text))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .occlude()
        .on_click(cx.listener(|workspace, _, window, cx| workspace.show_updates(window, cx)))
        .child(Icon::new(icons::PULL).xsmall())
        .child(text);
    Some(pill.into_any_element())
}

/// Says once that Fluxio has changed, with the way to what is new.
pub(super) fn installed(cx: &Context<Workspace>) -> Option<AnyElement> {
    let version = updates(cx)?.read(cx).installed()?;
    let title = SharedString::from(t!("update.installed.title", version = version));
    let news = button(
        "update-installed-news",
        t!("update.news"),
        Look::Main,
        cx,
        move |_: &mut Workspace, _, cx| {
            cx.open_url(&page_of(version));
            forget(cx);
        },
    );
    let close = button(
        "update-installed-close",
        t!("update.close"),
        Look::Plain,
        cx,
        |_: &mut Workspace, _, cx| forget(cx),
    );
    let theme = cx.theme();
    let card = div()
        .id("update-installed")
        .test_support()
        .aria_label(title.clone())
        .absolute()
        .bottom_3()
        .right_4()
        .w(zoomed(WIDTH))
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(zoomed(skin(cx).card_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .shadow_md()
        .text_sm()
        .occlude()
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(t!("update.installed.text").into_owned()),
        )
        .child(buttons([close, news]));
    Some(card.into_any_element())
}

fn forget(cx: &mut App) {
    if let Some(updates) = updates(cx) {
        updates.update(cx, |updates, cx| updates.forget_installed(cx));
    }
}

/// What the settings say of the last search.
pub fn last_search(cx: &App) -> Option<SharedString> {
    let updates = updates(cx)?;
    let text = match updates.read(cx).step() {
        Step::Searching => t!("update.search.title").into_owned(),
        Step::Found(release, _) => t!("update.found.title", version = release.version).into_owned(),
        Step::Downloading(release, _) => {
            t!("update.download.title", version = release.version).into_owned()
        }
        Step::Ready(release, _) => t!("update.ready.title", version = release.version).into_owned(),
        Step::UpToDate => [
            Some(t!("update.none.title").into_owned()),
            last_check_text(cx),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
        Step::Failed(failure, _) => failure_title(failure),
        Step::Idle => last_check_text(cx)?,
    };
    Some(text.into())
}

/// `Fluxio 1.0.0`, for the settings.
pub(super) fn name_of(version: Version) -> String {
    format!("Fluxio {version}")
}
