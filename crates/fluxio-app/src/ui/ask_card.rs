//! What git asks while it works, on a card over the tab where it works.

use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;

use fluxio_core::{HIDDEN_SECRET, is_token};
use fluxio_git::actions::GitFailure;
use fluxio_git::ask::{Answer, Asked, News, Question, Work};
use fluxio_git::server::Server;
use futures::channel::oneshot;
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AsyncApp, Context, Entity, FocusHandle, Global, SharedString,
    Subscription, Task, TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG};
use super::branch_actions::{Look, button, buttons, dialog, title};
use super::theme::skin;
use super::{icons, zoomed};
use crate::i18n::edit_menu;

/// How often the card looks whether its answer is still waited for.
const CHECK_EVERY: Duration = Duration::from_millis(100);

/// The program that git starts to ask something: Fluxio itself. Without it, nothing can be asked.
pub struct Asker(pub PathBuf);

impl Global for Asker {}

pub(super) fn asker(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Asker>().map(|asker| asker.0.clone())
}

/// A tab whose work may ask something.
pub(super) trait Asks: Sized + 'static {
    /// The card on screen, if any.
    fn card(&mut self) -> &mut Option<Entity<AskCard>>;

    /// The card has just come, or gone: the window has its keyboard and its tabs to look after.
    fn ask_changed(&mut self, cx: &mut Context<Self>);

    /// The user does not answer: what asked has to stop.
    fn give_up(&mut self, cx: &mut Context<Self>);
}

/// Follows `work` to its end, with a card over `view` each time it asks something; `purpose` says
/// there what the answer is for.
pub(super) async fn follow<V: Asks, T: Send + 'static, P: Send + 'static>(
    mut work: Work<T, P>,
    view: &WeakEntity<V>,
    purpose: String,
    progress: impl Fn(&mut V, P, &mut Context<V>),
    cx: &mut AsyncApp,
) -> Result<T, GitFailure> {
    loop {
        let next = cx.background_spawn(async move { (work.next(), work) });
        let news;
        (news, work) = next.await;
        match news {
            Some(News::Progress(how_far)) => {
                let _ = view.update(cx, |view, cx| progress(view, how_far, cx));
            }
            Some(News::Asked(asked)) => ask(asked, view, &purpose, cx).await,
            Some(News::Ended(result)) => return result,
            None => return Err(GitFailure::default()),
        }
    }
}

/// Shows a card until it is answered, or not waited for any more.
async fn ask<V: Asks>(asked: Asked, view: &WeakEntity<V>, purpose: &str, cx: &mut AsyncApp) {
    if !matches!(asked.question, Question::Login { .. }) {
        return;
    }
    let (sender, end) = oneshot::channel();
    let shown = view.update(cx, |view, cx| {
        let purpose = purpose.to_owned();
        let card = cx.new(|cx| AskCard::new(asked, purpose, sender, cx));
        *view.card() = Some(card.clone());
        view.ask_changed(cx);
        card
    });
    // Without a view, the question was refused.
    let Ok(card) = shown else {
        return;
    };
    let end = end.await;
    if let Some(window) = card.read_with(cx, |card, _| card.window) {
        let _ = window.update(cx, |_, window, cx| {
            card.update(cx, |card, cx| card.give_keyboard_back(window, cx))
        });
    }
    let _ = view.update(cx, |view, cx| {
        // Stopped before the question is refused: git then has nothing to say.
        if end == Ok(End::GaveUp) {
            view.give_up(cx);
        }
        *view.card() = None;
        view.ask_changed(cx);
    });
}

#[derive(Debug, PartialEq, Eq)]
enum End {
    Answered,
    GaveUp,
    /// The server has not waited, or git was stopped.
    TooLate,
}

/// A site that wants a token, and the page where one is made with its name and its rights.
struct Site {
    name: &'static str,
    server: &'static str,
    page: &'static str,
}

const SITES: [Site; 2] = [
    Site {
        name: "GitHub",
        server: "https://github.com",
        page: "https://github.com/settings/personal-access-tokens/new?name=Fluxio&contents=write&workflows=write",
    },
    Site {
        name: "GitLab",
        server: "https://gitlab.com",
        page: "https://gitlab.com/-/user_settings/personal_access_tokens?name=Fluxio&scopes=read_repository,write_repository",
    },
];

struct Fields {
    user: Entity<InputState>,
    secret: Entity<InputState>,
    _events: [Subscription; 2],
}

pub struct AskCard {
    /// Dropped without an answer, it is refused.
    asked: Option<Asked>,
    purpose: String,
    /// Made once there is a window to draw them in.
    fields: Option<Fields>,
    focus: FocusHandle,
    window: Option<AnyWindowHandle>,
    /// What had the keyboard before the card.
    before: Option<FocusHandle>,
    end: Option<oneshot::Sender<End>>,
    _watch: Task<()>,
}

impl AskCard {
    fn new(
        asked: Asked,
        purpose: String,
        end: oneshot::Sender<End>,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = cx.spawn(async move |card, cx| {
            loop {
                cx.background_executor().timer(CHECK_EVERY).await;
                let goes_on = card.update(cx, |card: &mut Self, _| {
                    let is_over = card.asked.as_ref().is_none_or(Asked::is_over);
                    if is_over {
                        card.end(End::TooLate);
                    }
                    !is_over
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
        Self {
            asked: Some(asked),
            purpose,
            fields: None,
            focus: cx.focus_handle(),
            window: None,
            before: None,
            end: Some(end),
            _watch: watch,
        }
    }

    /// The question stays open until the view has seen the end.
    fn end(&mut self, end: End) {
        if let Some(sender) = self.end.take() {
            let _ = sender.send(end);
        }
    }

    pub(super) fn cancel(&mut self) {
        self.end(End::GaveUp);
    }

    /// The name git has already, which cannot be changed any more.
    fn known_user(&self) -> Option<&str> {
        match &self.asked.as_ref()?.question {
            Question::Login { user, .. } => user.as_deref(),
            _ => None,
        }
    }

    /// Where the login goes, as `https://example.test`.
    fn server(&self) -> &str {
        match self.asked.as_ref().map(|asked| &asked.question) {
            Some(Question::Login { server, .. }) => server,
            _ => "",
        }
    }

    fn site(&self) -> Option<&'static Site> {
        let server = self.server();
        SITES.iter().find(|site| {
            let rest = server.strip_prefix(site.server);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        self.window = Some(window.window_handle());
        if self.fields.is_none() {
            let known = self.known_user();
            let refused = self.asked.as_ref().and_then(|asked| asked.user.as_deref());
            let name = known.or(refused).unwrap_or_default();
            // Some addresses hold a token in place of a name.
            let name = if is_token(name) { HIDDEN_SECRET } else { name }.to_owned();
            let user = cx.new(|cx| InputState::new(window, cx).default_value(name));
            let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
            let events =
                [&user, &secret].map(|field| {
                    cx.subscribe_in(field, window, |card, _, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::PressEnter { .. } => card.press_enter(window, cx),
                            InputEvent::Change => cx.notify(),
                            _ => {}
                        }
                    })
                });
            self.fields = Some(Fields {
                user,
                secret,
                _events: events,
            });
        }
        self.fields.as_ref().expect("the fields were just made")
    }

    /// Takes the keyboard, unless it is in the card already.
    pub(super) fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.contains_focused(window, cx) {
            self.before = window.focused(cx);
            self.go_to_first(window, cx);
        }
    }

    /// Puts the keyboard in the first field to fill.
    fn go_to_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_known = self.known_user().is_some();
        let fields = self.fields(window, cx);
        let first = match is_known || !fields.user.read(cx).value().trim().is_empty() {
            true => fields.secret.clone(),
            false => fields.user.clone(),
        };
        first.update(cx, |field, cx| field.focus(window, cx));
    }

    fn give_keyboard_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take()
            && self.focus.contains_focused(window, cx)
        {
            before.focus(window, cx);
        }
    }

    /// What was typed, once nothing is missing.
    fn answer(&self, cx: &App) -> Option<Answer> {
        let fields = self.fields.as_ref()?;
        let typed = fields.user.read(cx).value();
        let user = self.known_user().unwrap_or(typed.trim()).to_owned();
        let secret = fields.secret.read(cx).value();
        // A copied token often comes with a space; a password may well end with one.
        let secret = match self.site() {
            Some(_) => secret.trim(),
            None => &secret,
        };
        let is_ready = !secret.is_empty() && (!user.is_empty() || self.known_user().is_some());
        is_ready.then(|| Answer::Login {
            user,
            secret: secret.to_owned(),
        })
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(answer) = self.answer(cx) else {
            return;
        };
        if let Some(asked) = self.asked.take() {
            asked.answer(answer);
        }
        self.end(End::Answered);
    }

    /// Goes to the field left empty, or answers.
    fn press_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.answer(cx) {
            Some(_) => self.confirm(cx),
            None => self.go_to_first(window, cx),
        }
    }
}

impl Render for AskCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A click beside the fields leaves them the keyboard.
        if self.focus.is_focused(window) {
            self.go_to_first(window, cx);
        }
        let fields = self.fields(window, cx);
        let (user, secret) = (fields.user.clone(), fields.secret.clone());
        let server = self.server();
        let in_clear = server.starts_with("http://");
        let name = Server {
            address: server.to_owned(),
            user: None,
        };
        let name = name.name();
        let site = self.site();
        let refused = self.asked.as_ref().is_some_and(|asked| asked.refused);
        let refused = refused.then(|| match site {
            Some(_) => t!("ask.login.refused_token", server = name),
            None => t!("ask.login.refused", server = name),
        });
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let line = |id: &'static str, text: Cow<'static, str>, color| {
            let text = text.into_owned();
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .text_color(color)
                .child(text)
        };
        let field = |id: &'static str, label: Cow<'static, str>, input: Input| {
            let label = SharedString::from(label);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(label.clone()))
                .child(input.id(id).aria_label(label).context_menu(edit_menu))
        };
        let user = Input::new(&user)
            .readonly(self.known_user().is_some())
            .content_type(InputContentType::Username);
        let label = match site {
            Some(_) => t!("ask.login.token"),
            None => t!("ask.login.secret"),
        };
        let eye = eye(&secret, cx);
        let secret = Input::new(&secret)
            .content_type(InputContentType::Password)
            .suffix(eye);
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title(t!("ask.login.title", server = name)))
            .child(line("ask-purpose", self.purpose.clone().into(), muted))
            .children(refused.map(|text| line("ask-refused", text, danger)))
            .child(field("ask-user", t!("ask.login.user"), user))
            .child(field("ask-secret", label, secret).children(site.map(|site| note(site, cx))))
            .when(in_clear, |card| {
                card.child(line("ask-in-clear", t!("ask.login.in_clear"), danger).text_xs())
            })
            .child(buttons([
                button(
                    "ask-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |card: &mut Self, _, _| card.cancel(),
                ),
                button(
                    "ask-confirm",
                    t!("ask.login.confirm"),
                    match self.answer(cx) {
                        Some(_) => Look::Main,
                        None => Look::Off,
                    },
                    cx,
                    |card: &mut Self, _, cx| card.confirm(cx),
                ),
            ]));
        dialog(card, cx)
            .id("ask-card")
            .track_focus(&self.focus)
            .key_context(DIALOG)
            .on_action(cx.listener(|card, _: &CloseOverlay, _, _| card.cancel()))
    }
}

/// Shows what is typed in a secret field, or hides it again.
fn eye(secret: &Entity<InputState>, cx: &App) -> AnyElement {
    let (text, icon) = match secret.read(cx).presentation().is_masked() {
        true => (t!("ask.show"), icons::SHOW),
        false => (t!("ask.hide"), icons::HIDE),
    };
    let secret = secret.clone();
    div()
        .id("ask-eye")
        .test_support()
        .aria_label(text)
        .flex_none()
        .px_1()
        .rounded(zoomed(skin(cx).row_radius))
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            secret.update(cx, |secret, cx| secret.toggle_masked(window, cx))
        })
        .child(Icon::new(icon).xsmall())
        .into_any_element()
}

/// What a site wants, and where to get it.
fn note(site: &'static Site, cx: &App) -> AnyElement {
    let note = match site.name {
        "GitHub" => t!("ask.login.no_password", site = site.name),
        _ => t!("ask.login.no_password_with_two", site = site.name),
    };
    let make = SharedString::from(t!("ask.login.make_token"));
    div()
        .flex()
        .justify_between()
        .gap_3()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(div().min_w_0().child(note.into_owned()))
        .child(
            div()
                .id("ask-make-token")
                .test_support()
                .aria_label(make.clone())
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .text_color(cx.theme().link)
                .cursor_pointer()
                .on_click(|_, _, cx| cx.open_url(site.page))
                .child(make)
                .child(Icon::new(icons::OUTSIDE).xsmall()),
        )
        .into_any_element()
}
