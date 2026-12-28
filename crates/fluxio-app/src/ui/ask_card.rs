//! What git asks while it works, on a card over the tab where it works.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fluxio_core::{HIDDEN_SECRET, is_token};
use fluxio_git::actions::{GitFailure, GitProblem};
use fluxio_git::ask::{Answer, Asked, News, Published, Question, Work};
use fluxio_git::hook_run::{FailedHook, HookRun, RunningHook};
use fluxio_git::large_files::LargeFile;
use fluxio_git::programs::TerminalEnv;
use fluxio_git::server::{Server, keeps_logins};
use futures::channel::oneshot;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AsyncApp, ClipboardItem, Context, Entity, FocusHandle,
    Global, KeyDownEvent, SharedString, Subscription, Task, TestSupportExt, WeakEntity, Window,
    div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG};
use super::branch_actions::{Look, button, buttons, dialog, title};
use super::theme::{code_font, skin};
use super::{form, icons, zoomed};
use crate::host::System;
use crate::i18n::edit_menu;
use crate::keeping::{Place, forget_answers, keep, recall};
use crate::model::format::size_text;
use crate::settings::{Settings, change_settings, settings_dir};
use crate::vault::vault;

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

    /// Git LFS has come this far with a file.
    fn large_file(&mut self, file: LargeFile, cx: &mut Context<Self>);
    /// Git ends without some large files.
    fn left_out(&mut self, problem: GitProblem);
    /// A hook has been running for a while, or has ended.
    fn hook_runs(&mut self, _: Option<RunningHook>, _: &mut Context<Self>) {}
    /// A hook failed once the work was done.
    fn hook_failed(&mut self, _: Box<FailedHook>) {}

    /// How the hooks ended.
    fn hooks_ran(&mut self, _: Vec<HookRun>, _: &mut Context<Self>) {}

    /// The user does not answer: what asked has to stop.
    fn give_up(&mut self, cx: &mut Context<Self>);
}

/// What a card has to know of the action that asks.
pub(super) struct Reason {
    /// What the answer is for.
    pub purpose: String,
    /// Whether git keeps the logins of a server itself.
    pub git_keeps: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// The reason of an action that this git runs in `folder`.
pub(super) fn reason(purpose: String, git: &Path, env: &TerminalEnv, folder: &Path) -> Reason {
    let (git, env, folder) = (git.to_owned(), env.clone(), folder.to_owned());
    Reason {
        purpose,
        git_keeps: Arc::new(move |server| keeps_logins(&git, &env, &folder, server)),
    }
}

/// What the user has typed, to be kept once it has worked; the last part says whether for long.
type Typed = Vec<(Place, String, bool)>;

/// Follows `work` to its end, with a card over `view` each time it asks something that the user
/// has not answered before.
pub(super) async fn follow<V: Asks, T: Send + 'static, P: Send + 'static>(
    mut work: Work<T, P>,
    view: &WeakEntity<V>,
    reason: Reason,
    progress: impl Fn(&mut V, P, &mut Context<V>),
    cx: &mut AsyncApp,
) -> Result<T, GitFailure> {
    let mut typed = Typed::new();
    loop {
        let next = cx.background_spawn(async move { (work.next(), work) });
        let news;
        (news, work) = next.await;
        match news {
            Some(News::Progress(how_far)) => {
                let _ = view.update(cx, |view, cx| progress(view, how_far, cx));
            }
            Some(News::LargeFile(file)) => {
                let _ = view.update(cx, |view, cx| view.large_file(file, cx));
            }
            Some(News::LeftOut(problem)) => {
                let _ = view.update(cx, |view, _| view.left_out(problem));
            }
            Some(News::Hook(hook)) => {
                let _ = view.update(cx, |view, cx| view.hook_runs(hook, cx));
            }
            Some(News::HookFailed(hook)) => {
                let _ = view.update(cx, |view, _| view.hook_failed(hook));
            }
            Some(News::HooksRan(runs)) => {
                let _ = view.update(cx, |view, cx| view.hooks_ran(runs, cx));
            }
            Some(News::Asked(asked)) => ask(asked, view, &reason, &mut typed, cx).await,
            Some(News::Ended(result)) => {
                if result
                    .as_ref()
                    .map_or_else(|failure| failure.done, |_| true)
                {
                    for (place, secret, for_long) in typed {
                        keep(place, secret, for_long, cx).await;
                    }
                }
                return result;
            }
            None => return Err(GitFailure::default()),
        }
    }
}

/// `film.mov, 12.0 MiB of 86.0 MiB`, for a file on its way.
pub(super) fn large_file_text(file: &LargeFile) -> String {
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let (done, size) = (size_text(file.done), size_text(file.size));
    match file.is_sent {
        true => t!("lfs.sending", name = name, done = done, size = size),
        false => t!("lfs.receiving", name = name, done = done, size = size),
    }
    .into_owned()
}

/// Shows a card until it is answered, or not waited for any more.
async fn ask<V: Asks>(
    asked: Asked,
    view: &WeakEntity<V>,
    reason: &Reason,
    typed: &mut Typed,
    cx: &mut AsyncApp,
) {
    if asked.refused {
        cx.update(|cx| forget_answers(&asked.question, cx));
    } else if let Some(answer) = recall(&asked.question, cx).await {
        return asked.answer(answer);
    }
    let keeping = keeping(&asked.question, reason, cx).await;
    let (sender, end) = oneshot::channel();
    let shown = view.update(cx, |view, cx| {
        let purpose = reason.purpose.clone();
        let card = cx.new(|cx| AskCard::new(asked, purpose, keeping, sender, cx));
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
        // Refused now: git may go on only once it knows.
        card.update(cx, |card, _| card.asked = None);
        if let Some(answer) = card.update(cx, |card, _| card.typed.take()) {
            typed.retain(|(place, ..)| *place != answer.0);
            typed.push(answer);
        }
        *view.card() = None;
        view.ask_changed(cx);
    });
}

/// Who can keep what the user types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeping {
    /// The vault of the system, if the user wants it.
    Vault(bool),
    /// Git itself, whatever the user wants.
    Git,
    /// Nobody, once Fluxio is closed.
    Nobody,
}

async fn keeping(question: &Question, reason: &Reason, cx: &mut AsyncApp) -> Keeping {
    match question {
        Question::Login { server, .. } => {
            let (server, git_keeps) = (server.clone(), reason.git_keeps.clone());
            if cx.background_spawn(async move { git_keeps(&server) }).await {
                return Keeping::Git;
            }
        }
        Question::Password { .. } | Question::Passphrase { key: Some(_) } => {}
        _ => return Keeping::Nobody,
    }
    let Some(is_there) = cx.update(|cx| Some(vault(cx)?.is_there(cx))) else {
        return Keeping::Nobody;
    };
    match is_there.await {
        true => cx.update(|cx| Keeping::Vault(Settings::load(&settings_dir(cx)).keeps_logins)),
        false => Keeping::Nobody,
    }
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
    /// Only for a login.
    user: Option<Entity<InputState>>,
    secret: Entity<InputState>,
    _events: Vec<Subscription>,
}

pub struct AskCard {
    /// Dropped without an answer, it is refused.
    asked: Option<Asked>,
    purpose: String,
    keeping: Keeping,
    /// What was answered, for the one who shows the card.
    typed: Option<(Place, String, bool)>,
    /// Made once there is a window to draw them in; some questions have none.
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
        keeping: Keeping,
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
            keeping,
            typed: None,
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

    fn is_login(&self) -> bool {
        let question = self.asked.as_ref().map(|asked| &asked.question);
        matches!(question, Some(Question::Login { .. }))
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

    /// Whether something has to be typed.
    fn is_typed(&self) -> bool {
        let question = self.asked.as_ref().map(|asked| &asked.question);
        !matches!(
            question,
            None | Some(Question::NewServer(_) | Question::Touch { .. })
        )
    }

    fn make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        if self.fields.is_some() || !self.is_typed() {
            return;
        }
        let user = self.is_login().then(|| {
            let known = self.known_user();
            let refused = self.asked.as_ref().and_then(|asked| asked.user.as_deref());
            let name = known.or(refused).unwrap_or_default();
            // Some addresses hold a token in place of a name.
            let name = if is_token(name) { HIDDEN_SECRET } else { name }.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(name))
        });
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let events = user.iter().chain([&secret]).map(|field| {
            cx.subscribe_in(
                field,
                window,
                |card, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => card.press_enter(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
        });
        let events = events.collect();
        self.fields = Some(Fields {
            user,
            secret,
            _events: events,
        });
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
        self.make_fields(window, cx);
        let is_known = self.known_user().is_some();
        let Some(fields) = &self.fields else {
            return self.focus.focus(window, cx);
        };
        let user = fields.user.as_ref().filter(|_| !is_known);
        let user = user.filter(|user| user.read(cx).value().trim().is_empty());
        let first = user.unwrap_or(&fields.secret).clone();
        first.update(cx, |field, cx| field.focus(window, cx));
    }

    fn give_keyboard_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take()
            && self.focus.contains_focused(window, cx)
        {
            before.focus(window, cx);
        }
    }

    /// The answer, once nothing is missing.
    fn answer(&self, cx: &App) -> Option<Answer> {
        if let Question::NewServer(server) = &self.asked.as_ref()?.question {
            let deceives = matches!(server.published(), Published::Other(_));
            return (!deceives).then_some(Answer::Trust);
        }
        let fields = self.fields.as_ref()?;
        let secret = fields.secret.read(cx).value();
        let Some(user) = &fields.user else {
            return (!secret.is_empty()).then(|| Answer::Text(secret.to_string()));
        };
        let typed = user.read(cx).value();
        let user = self.known_user().unwrap_or(typed.trim()).to_owned();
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
        let Some(asked) = self.asked.take() else {
            return;
        };
        let for_long = self.keeping == Keeping::Vault(true);
        // What git keeps, it gives by itself the next time.
        self.typed = Place::of(&asked.question, &answer)
            .filter(|_| self.keeping != Keeping::Git)
            .map(|(place, secret)| (place, secret, for_long));
        if let Keeping::Vault(keeps) = self.keeping {
            let change = |settings: &mut Settings| settings.keeps_logins = keeps;
            change_settings(&settings_dir(cx), change, cx);
        }
        asked.answer(answer);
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

/// The words of a card.
#[derive(Default)]
struct Words {
    title: String,
    purpose: String,
    refused: Option<String>,
    /// Shown as it is, from SSH or from a server; the text of a fingerprint can be copied.
    code: Option<(String, bool)>,
    /// What the user has to know, and whether it is good news, bad news or neither.
    notes: Vec<(String, Tone)>,
    secret: String,
    confirm: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Good,
    Bad,
    Plain,
}

impl AskCard {
    fn words(&self) -> Words {
        let Some(asked) = &self.asked else {
            return Words::default();
        };
        let purpose = self.purpose.clone();
        let refused = |text: Cow<'static, str>| asked.refused.then(|| text.into_owned());
        match &asked.question {
            Question::Login { server, .. } => {
                let server = Server {
                    address: server.clone(),
                    user: None,
                };
                let name = server.name();
                let is_known = self.site().is_some();
                Words {
                    title: t!("ask.login.title", server = name).into_owned(),
                    purpose,
                    refused: refused(match is_known {
                        true => t!("ask.login.refused_token", server = name),
                        false => t!("ask.login.refused", server = name),
                    }),
                    secret: match is_known {
                        true => t!("ask.login.token"),
                        false => t!("ask.login.secret"),
                    }
                    .into_owned(),
                    confirm: t!("ask.login.confirm").into_owned(),
                    ..Default::default()
                }
            }
            Question::Passphrase { key } => Words {
                title: t!("ask.passphrase.title").into_owned(),
                purpose: match key.as_deref().map(file_name) {
                    Some(key) => {
                        let purpose = in_sentence(&purpose);
                        t!("ask.passphrase.key", key = key, purpose = purpose).into_owned()
                    }
                    None => purpose,
                },
                refused: refused(t!("ask.passphrase.refused")),
                secret: t!("ask.passphrase.secret").into_owned(),
                confirm: t!("ask.passphrase.confirm").into_owned(),
                ..Default::default()
            },
            Question::Password { account } => {
                let server = account.rsplit('@').next().unwrap_or(account);
                Words {
                    title: t!("ask.password.title", account = account).into_owned(),
                    purpose,
                    refused: refused(t!("ask.password.refused", server = server)),
                    secret: t!("ask.password.secret").into_owned(),
                    confirm: t!("ask.login.confirm").into_owned(),
                    ..Default::default()
                }
            }
            Question::NewServer(server) => {
                let print = t!("ask.server.print", kind = server.kind);
                let mut notes = vec![match server.published() {
                    Published::Same(site) => (t!("ask.server.same", site = site), Tone::Good),
                    Published::Other(site) => (t!("ask.server.other", site = site), Tone::Bad),
                    Published::Unknown => (t!("ask.server.unknown"), Tone::Plain),
                }];
                if server.has_other_key {
                    notes.push((t!("ask.server.has_other_key"), Tone::Plain));
                }
                let notes = notes.into_iter();
                Words {
                    title: t!("ask.server.title", server = server.name).into_owned(),
                    purpose: format!("{purpose} {print}"),
                    code: Some((server.fingerprint.clone(), true)),
                    notes: notes
                        .map(|(text, tone)| (text.into_owned(), tone))
                        .collect(),
                    confirm: t!("ask.server.confirm").into_owned(),
                    ..Default::default()
                }
            }
            Question::Touch { key } => Words {
                title: t!("ask.touch.title").into_owned(),
                purpose,
                code: Some((key.clone(), false)),
                ..Default::default()
            },
            Question::Other { text } => {
                // SSH writes first who a server asks: `(git@example.test) Code:`.
                let asked_by = text
                    .strip_prefix('(')
                    .and_then(|rest| rest.split_once(") "))
                    .and_then(|(account, text)| Some((account.rsplit_once('@')?.1, text)));
                let (title, text) = match asked_by {
                    Some((server, text)) => (t!("ask.other.title", server = server), text),
                    None => (t!("ask.other.title_unknown"), text.as_str()),
                };
                Words {
                    title: title.into_owned(),
                    purpose,
                    refused: refused(t!("ask.other.refused")),
                    code: Some((text.to_owned(), false)),
                    notes: vec![(t!("ask.other.not_kept").into_owned(), Tone::Plain)],
                    secret: t!("ask.other.secret").into_owned(),
                    confirm: t!("ask.other.confirm").into_owned(),
                }
            }
        }
    }

    /// Whether to keep what is typed, or who does it already.
    fn render_keeping(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let keeps = match self.keeping {
            Keeping::Vault(keeps) => keeps,
            Keeping::Nobody => return None,
            Keeping::Git => {
                let text = t!("ask.keep.git").into_owned();
                let note = div()
                    .id("ask-kept-by-git")
                    .test_support()
                    .aria_label(text.clone())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(text);
                return Some(note.into_any_element());
            }
        };
        let label = match System::HERE {
            System::Mac => t!("ask.keep.mac"),
            System::Windows => t!("ask.keep.windows"),
            System::Linux => t!("ask.keep.linux"),
        };
        let label = label.into_owned();
        let keep = Checkbox::new(("ask-keep", 0usize))
            .label(label.clone())
            .checked(keeps)
            .on_click(cx.listener(|card, keeps: &bool, _, cx| {
                card.keeping = Keeping::Vault(*keeps);
                cx.notify();
            }));
        let keep = div()
            .id("ask-keep")
            .test_support()
            .aria_label(form::marked(&label, keeps))
            .child(keep);
        Some(keep.into_any_element())
    }

    fn render_fields(&self, words: &Words, cx: &App) -> Vec<AnyElement> {
        let Some(fields) = &self.fields else {
            return vec![];
        };
        let muted = cx.theme().muted_foreground;
        let field = |id: &'static str, label: SharedString, input: Input| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(label.clone()))
                .child(input.id(id).aria_label(label).context_menu(edit_menu))
        };
        let user = fields.user.as_ref().map(|user| {
            let user = Input::new(user)
                .readonly(self.known_user().is_some())
                .content_type(InputContentType::Username);
            field("ask-user", t!("ask.login.user").into(), user).into_any_element()
        });
        let secret = Input::new(&fields.secret)
            .content_type(InputContentType::Password)
            .suffix(eye(&fields.secret, cx));
        let secret = field("ask-secret", words.secret.clone().into(), secret);
        let secret = secret.children(self.site().map(|site| note(site, cx)));
        user.into_iter()
            .chain([secret.into_any_element()])
            .collect()
    }
}

impl Render for AskCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_fields(window, cx);
        // A click beside the fields leaves them the keyboard.
        if self.fields.is_some() && self.focus.is_focused(window) {
            self.go_to_first(window, cx);
        }
        let words = self.words();
        let theme = cx.theme();
        let (danger, success, muted) = (theme.danger, theme.success, theme.muted_foreground);
        let line = |id: &'static str, text: String, color| {
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .text_color(color)
                .child(text)
        };
        let answer = self.answer(cx);
        // An unknown server is trusted on purpose, not in passing.
        let is_sure = !words.notes.iter().any(|(_, tone)| *tone == Tone::Plain) || self.is_typed();
        let cannot_answer = !self.is_typed() && answer.is_none();
        let confirm = (!cannot_answer).then(|| {
            let look = match answer {
                Some(_) if is_sure => Look::Main,
                Some(_) => Look::Plain,
                None => Look::Off,
            };
            let text = words.confirm.clone();
            button("ask-confirm", text, look, cx, |card: &mut Self, _, cx| {
                card.confirm(cx)
            })
        });
        let is_refused_here = words.notes.iter().any(|(_, tone)| *tone == Tone::Bad);
        let cancel = match is_refused_here {
            true => t!("branch.close"),
            false => t!("branch.cancel"),
        };
        let cancel = button(
            "ask-cancel",
            cancel,
            Look::Plain,
            cx,
            |card: &mut Self, _, _| card.cancel(),
        );
        let in_clear = self.server().starts_with("http://");
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title(words.title.clone()))
            .child(line("ask-purpose", words.purpose.clone(), muted))
            .children(
                words
                    .refused
                    .clone()
                    .map(|text| line("ask-refused", text, danger)),
            )
            .children(words.code.clone().map(|(text, can_copy)| match can_copy {
                true => copyable("ask-code", text, cx),
                false => code("ask-code", text, None, cx),
            }))
            .children(self.render_fields(&words, cx))
            .when(in_clear, |card| {
                let text = t!("ask.login.in_clear").into_owned();
                card.child(line("ask-in-clear", text, danger).text_xs())
            })
            .children(words.notes.iter().enumerate().map(|(i, (text, tone))| {
                let color = match tone {
                    Tone::Good => success,
                    Tone::Bad => danger,
                    Tone::Plain => muted,
                };
                div()
                    .id(("ask-note", i))
                    .test_support()
                    .aria_label(text.clone())
                    .text_xs()
                    .text_color(color)
                    .child(text.clone())
            }))
            .children(self.render_keeping(cx))
            .child(buttons([cancel].into_iter().chain(confirm)));
        let enter_is_enough = is_sure && !self.is_typed();
        dialog(card, window, cx)
            .id("ask-card")
            .track_focus(&self.focus)
            .key_context(DIALOG)
            .on_action(cx.listener(|card, _: &CloseOverlay, _, _| card.cancel()))
            .when(enter_is_enough, |card| {
                card.on_key_down(cx.listener(|card, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "enter" {
                        card.confirm(cx);
                    }
                }))
            })
    }
}

/// The last part of a path, whatever the system that wrote it.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The sentence, to be put after another word.
fn in_sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_lowercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Text as a program writes it.
fn code(id: &'static str, text: String, button: Option<AnyElement>, cx: &App) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().muted)
        .child(
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .flex_1()
                .min_w_0()
                .font_family(code_font(cx))
                .text_xs()
                .child(text),
        )
        .children(button)
        .into_any_element()
}

/// The same, with a button that copies it.
pub(super) fn copyable(id: &'static str, text: String, cx: &App) -> AnyElement {
    let copied = text.clone();
    let button = div()
        .id("copy-code")
        .test_support()
        .aria_label(t!("edit_menu.copy"))
        .flex_none()
        .px_1()
        .rounded(zoomed(skin(cx).row_radius))
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        })
        .child(Icon::new(icons::COPY).xsmall());
    code(id, text, Some(button.into_any_element()), cx)
}

/// The command that forgets the key a server had, to give to a terminal.
pub(super) fn forget_key(server: &Server) -> Option<String> {
    let name = server.address.as_str();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || ".-_:".contains(c);
    match name.starts_with('[') {
        // Only a name goes to a terminal.
        true if name.chars().all(|c| is_plain(c) || "[]".contains(c)) => {
            Some(format!("ssh-keygen -R \"{name}\""))
        }
        false if name.chars().all(is_plain) && !name.starts_with('-') => {
            Some(format!("ssh-keygen -R {name}"))
        }
        _ => None,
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
