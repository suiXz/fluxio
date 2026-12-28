//! The card about the next version of Fluxio: is there one, what is in it, and how it comes.

use std::time::Duration;

use fluxio_update::{Obstacle, Release, Version};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    SharedString, Subscription, Task, TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG, install_menus};
use super::branch_actions::{Look, button, buttons, dialog};
use super::form::gauge;
use super::logo::logo;
use super::movable::handle;
use super::theme::skin;
use super::workspace::{OpenWorkspaces, Workspace, git_at_work, open_workspace_window, restart};
use super::zoomed;
use crate::model::format::size_text;
use crate::model::update_notes::headlines;
use crate::settings::settings_dir;
use crate::updates::{Failure, Place, Step, Updates, Way, page_of, updates};

/// How often the card looks whether git has finished.
const CHECK_EVERY: Duration = Duration::from_millis(200);

/// Follows the versions of Fluxio from now on; the menu says when one is ready.
pub fn start(place: Place, cx: &mut App) {
    let updates = crate::updates::start(place, cx);
    let mut told = None;
    cx.observe(&updates, move |updates, cx| {
        // The pill of each window, and the settings.
        cx.refresh_windows();
        let ready = updates.read(cx).ready();
        if ready != told {
            told = ready;
            install_menus(cx);
        }
    })
    .detach();
}

/// Shows the card in the window in use, or in another one with tabs, and looks for a version.
pub fn check_for_updates(cx: &mut App) {
    if let Some(updates) = updates(cx) {
        updates.update(cx, |updates, cx| updates.search(cx));
        show_updates(cx);
    }
}

fn show_updates(cx: &mut App) {
    let open = cx.default_global::<OpenWorkspaces>().all();
    let active = cx.active_window();
    let window_of = |workspace: &WeakEntity<Workspace>, cx: &App| {
        let workspace = workspace.upgrade()?;
        Some((workspace.read(cx).window, workspace))
    };
    let open: Vec<_> = open.iter().filter_map(|w| window_of(w, cx)).collect();
    let in_use = open.iter().find(|(window, _)| Some(*window) == active);
    if let Some((window, workspace)) = in_use.or(open.last()) {
        return show_in(*window, workspace, cx);
    }
    let opening = open_workspace_window(settings_dir(cx), None, cx);
    cx.spawn(async move |cx| {
        if let Ok((window, workspace)) = opening.await {
            cx.update(|cx| show_in(window, &workspace, cx));
        }
    })
    .detach();
}

fn show_in(window: AnyWindowHandle, workspace: &Entity<Workspace>, cx: &mut App) {
    let _ = window.update(cx, |_, window, cx| {
        window.activate_window();
        workspace.update(cx, |workspace, cx| workspace.show_updates(window, cx));
    });
}

impl Workspace {
    pub fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_update_card(window, cx);
    }

    /// Restarts for the version that is ready; the card opens only if git works somewhere.
    pub(super) fn restart_for_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.open_update_card(window, cx) {
            // Looking for git at work reads this workspace.
            cx.defer(move |cx| card.update(cx, |card, cx| card.restart(cx)));
        }
    }

    fn open_update_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<UpdateCard>> {
        let updates = updates(cx)?;
        if self.setup.is_some() || self.dialog.is_some() {
            return None;
        }
        let card = cx.new(|cx| UpdateCard::new(updates, window, cx));
        let closed = cx.subscribe_in(&card, window, |workspace, _, _: &Closed, window, cx| {
            workspace.dialog = None;
            workspace.take_keyboard(window, cx);
            cx.notify();
        });
        self.palette = None;
        self.dialog = Some((card.clone().into(), closed));
        cx.notify();
        Some(card)
    }
}

struct Closed;

struct UpdateCard {
    updates: Entity<Updates>,
    focus: FocusHandle,
    /// The user wants to restart, but git works in this repository.
    busy: Option<String>,
    /// Restarts once git has finished.
    waiting: Option<Task<()>>,
    _changes: Subscription,
}

impl EventEmitter<Closed> for UpdateCard {}

/// What the card says at each step.
struct Page {
    title: SharedString,
    text: SharedString,
    body: Option<AnyElement>,
    buttons: Vec<AnyElement>,
}

impl UpdateCard {
    fn new(updates: Entity<Updates>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            _changes: cx.observe(&updates, |_, _, cx| cx.notify()),
            updates,
            focus,
            busy: None,
            waiting: None,
        }
    }

    /// Leaves the card; a download goes on.
    fn close(&mut self, cx: &mut Context<Self>) {
        self.updates.update(cx, |updates, cx| {
            updates.stop_search(cx);
            updates.stop_asking(cx);
        });
        cx.emit(Closed);
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        self.updates.update(cx, |updates, cx| updates.skip(cx));
        self.close(cx);
    }

    /// Restarts at once, unless git works somewhere.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.busy = git_at_work(cx);
        if self.busy.is_none() {
            self.close(cx);
            cx.defer(restart);
        }
        cx.notify();
    }

    fn wait_and_restart(&mut self, cx: &mut Context<Self>) {
        self.waiting = Some(cx.spawn(async move |this, cx| {
            while cx.update(|cx| git_at_work(cx).is_some()) {
                cx.background_executor().timer(CHECK_EVERY).await;
            }
            let _ = this.update(cx, |card, cx| card.restart(cx));
        }));
        cx.notify();
    }

    fn button(
        id: &'static str,
        text: impl Into<SharedString>,
        look: Look,
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        button(id, text, look, cx, move |card: &mut Self, _, cx| {
            act(card, cx)
        })
    }

    fn close_button(text: impl Into<SharedString>, cx: &Context<Self>) -> AnyElement {
        Self::button("update-close", text, Look::Plain, cx, Self::close)
    }

    /// The button that changes what the updates do.
    fn act_button(
        id: &'static str,
        text: impl Into<SharedString>,
        look: Look,
        cx: &Context<Self>,
        act: fn(&mut Updates, &mut Context<Updates>),
    ) -> AnyElement {
        Self::button(id, text, look, cx, move |card, cx| {
            card.updates.update(cx, act)
        })
    }

    /// The button that opens the page of a version, or the one of all of them.
    fn page_button(
        text: impl Into<SharedString>,
        look: Look,
        version: Option<Version>,
        cx: &Context<Self>,
    ) -> AnyElement {
        Self::button("update-page", text, look, cx, move |_, cx| {
            cx.open_url(&version.map_or_else(|| crate::updates::ADDRESS.into(), page_of))
        })
    }

    fn page(&self, cx: &Context<Self>) -> Page {
        let updates = self.updates.read(cx);
        let now = updates.now();
        match updates.step() {
            Step::Idle | Step::Searching => Page {
                title: t!("update.search.title").into(),
                text: t!("update.search.text", version = now).into(),
                body: None,
                buttons: vec![Self::close_button(t!("branch.cancel"), cx)],
            },
            Step::UpToDate => Page {
                title: t!("update.none.title").into(),
                text: t!("update.none.text", version = now).into(),
                body: None,
                buttons: vec![Self::close_button(t!("update.close"), cx)],
            },
            Step::Found(release, way) => self.found_page(release, way, cx),
            Step::Downloading(release, done) => {
                let size = updates.size(release);
                let text = match *done < size {
                    true => t!(
                        "update.download.done",
                        done = size_text(*done),
                        size = size_text(size)
                    ),
                    false => t!("update.download.checks"),
                };
                let part = *done as f32 / size.max(1) as f32;
                Page {
                    title: t!("update.download.title", version = release.version).into(),
                    text: t!("update.download.text").into(),
                    body: Some(progress(text.into(), part, cx)),
                    buttons: vec![
                        Self::act_button(
                            "update-stop",
                            t!("branch.cancel"),
                            Look::Plain,
                            cx,
                            Updates::stop_download,
                        ),
                        Self::button(
                            "update-close",
                            t!("update.download.background"),
                            Look::Main,
                            cx,
                            Self::close,
                        ),
                    ],
                }
            }
            Step::Ready(release, _) => self.ready_page(release, cx),
            Step::Failed(failure, _) => Self::failed_page(failure, cx),
        }
    }

    fn found_page(&self, release: &Release, way: &Way, cx: &Context<Self>) -> Page {
        let updates = self.updates.read(cx);
        let version = release.version;
        let size = size_text(updates.size(release));
        let available = t!("update.found.title", version = version);
        let by_hand = t!("update.by_hand.title", version = version);
        let (title, text) = match way {
            Way::Alone => (
                available,
                t!("update.found.text", now = updates.now(), size = size),
            ),
            Way::Sources => (available, t!("update.found.sources")),
            Way::ByHand(Obstacle::Misplaced) => (by_hand, t!("update.by_hand.misplaced")),
            Way::ByHand(Obstacle::Protected(folder)) => (
                by_hand,
                t!("update.by_hand.protected", folder = folder.display()),
            ),
        };
        let act = match way {
            Way::Alone => Self::act_button(
                "update-start",
                t!("update.start"),
                Look::Main,
                cx,
                Updates::download,
            ),
            Way::ByHand(_) => {
                Self::page_button(t!("update.by_hand.download"), Look::Main, Some(version), cx)
            }
            Way::Sources => {
                Self::page_button(t!("update.see_version"), Look::Main, Some(version), cx)
            }
        };
        let notes = headlines(&release.notes);
        Page {
            title: title.into(),
            text: text.into(),
            body: (!notes.is_empty()).then(|| news(&notes, version, cx)),
            buttons: vec![
                Self::button(
                    "update-skip",
                    t!("update.skip"),
                    Look::Plain,
                    cx,
                    Self::skip,
                ),
                Self::close_button(t!("update.later"), cx),
                act,
            ],
        }
    }

    fn ready_page(&self, release: &Release, cx: &Context<Self>) -> Page {
        let later = Self::close_button(t!("update.later"), cx);
        let Some(name) = &self.busy else {
            let now = Self::button(
                "update-restart",
                t!("update.ready.restart"),
                Look::Main,
                cx,
                Self::restart,
            );
            return Page {
                title: t!("update.ready.title", version = release.version).into(),
                text: t!("update.ready.text").into(),
                body: None,
                buttons: vec![later, now],
            };
        };
        let look = match self.waiting.is_some() {
            true => Look::Off,
            false => Look::Main,
        };
        let wait = Self::button(
            "update-wait",
            t!("update.busy.wait"),
            look,
            cx,
            Self::wait_and_restart,
        );
        Page {
            title: t!("update.busy.title").into(),
            text: t!("update.busy.text", name = name).into(),
            body: None,
            buttons: vec![later, wait],
        }
    }

    fn failed_page(failure: &Failure, cx: &Context<Self>) -> Page {
        let text = match failure {
            Failure::NoKey => t!("update.no_key.text"),
            Failure::Unreachable => t!("update.unreachable.text"),
            Failure::Refused => t!("update.refused.text"),
            Failure::Disk(why) => t!("update.disk.text", error = why),
        };
        let act = match failure {
            Failure::NoKey => Self::page_button(t!("about.versions"), Look::Main, None, cx),
            _ => Self::act_button(
                "update-again",
                t!("update.again"),
                Look::Main,
                cx,
                Updates::try_again,
            ),
        };
        Page {
            title: failure_title(failure).into(),
            text: text.into(),
            body: None,
            buttons: vec![Self::close_button(t!("update.close"), cx), act],
        }
    }
}

pub(super) fn failure_title(failure: &Failure) -> String {
    match failure {
        Failure::NoKey => t!("update.no_key.title"),
        Failure::Unreachable => t!("update.unreachable.title"),
        Failure::Refused => t!("update.refused.title"),
        Failure::Disk(_) => t!("update.disk.title"),
    }
    .into_owned()
}

/// How far the download has come.
fn progress(text: SharedString, part: f32, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(gauge(part, cx))
        .child(
            div()
                .id("update-progress")
                .test_support()
                .aria_label(text.clone())
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        )
        .into_any_element()
}

/// What is new, and the way to all of it.
fn news(notes: &[String], version: Version, cx: &App) -> AnyElement {
    let (muted, link) = (cx.theme().muted_foreground, cx.theme().link);
    let lines = notes.iter().map(|note| {
        div()
            .flex()
            .gap_2()
            .child(div().flex_none().text_color(muted).child("•"))
            .child(div().flex_1().min_w_0().child(note.clone()))
    });
    div()
        .id("update-news")
        .test_support()
        .aria_label(notes.join("\n"))
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().foreground.opacity(0.045))
        .child(
            div()
                .flex()
                .justify_between()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("update.news").into_owned()),
                )
                .child(
                    div()
                        .id("update-notes")
                        .test_support()
                        .text_color(link)
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(move |_, _, cx| cx.open_url(&page_of(version)))
                        .child(t!("update.read_all").into_owned()),
                ),
        )
        .children(lines)
        .into_any_element()
}

impl Render for UpdateCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page(cx);
        let heading = div()
            .flex()
            .items_center()
            .gap_3()
            .child(logo(zoomed(44.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("update-title")
                            .test_support()
                            .aria_label(page.title.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(page.title),
                    )
                    .child(
                        div()
                            .id("update-text")
                            .test_support()
                            .aria_label(page.text.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child(page.text),
                    ),
            );
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(handle("update-handle", heading))
            .children(page.body)
            .child(buttons(page.buttons));
        dialog(card, window, cx)
            .key_context(DIALOG)
            .track_focus(&self.focus)
            .on_action(cx.listener(|card, _: &CloseOverlay, _, cx| card.close(cx)))
    }
}
