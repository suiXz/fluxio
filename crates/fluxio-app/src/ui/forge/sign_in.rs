//! The card that signs in to a service: in the browser where Fluxio is known, with a token elsewhere.

use std::time::Duration;

use fluxio_core::{ForgeError, HostedRepo, Service};
use fluxio_forge::{Browser, Invitation, Reply, rights, token_page};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AsyncApp, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    SharedString, Subscription, Task, TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::explain;
use crate::accounts::{Account, Program, Proof, add, home_of, program};
use crate::i18n::edit_menu;
use crate::ui::actions::{CloseOverlay, DIALOG};
use crate::ui::branch_actions::{Look, button, buttons, dialog, title};
use crate::ui::theme::{code_font, skin};
use crate::ui::zoomed;

/// How much longer to wait each time a service finds that Fluxio asks too often.
const SLOWER: Duration = Duration::from_secs(5);

/// The card has nothing more to do.
pub struct Closed;

pub struct SignIn {
    step: Step,
    /// Has the keyboard when no field does.
    focus: FocusHandle,
    /// Stops when the user goes to another step.
    _work: Task<()>,
}

/// Where to sign in, for a repository that is there.
#[derive(Clone)]
struct Target {
    service: Service,
    repo: HostedRepo,
}

impl Target {
    /// `github.com`, or `dev.azure.com/organization`.
    fn place(&self) -> String {
        place(&home_of(self.service, &self.repo)).to_owned()
    }
}

/// An address as it is read aloud.
pub(in crate::ui) fn place(home: &str) -> &str {
    home.split_once("://").map_or(home, |(_, place)| place)
}

enum Step {
    Where(Where),
    Browser(InBrowser),
    Token(TokenForm),
    Done { account: Account, is_kept: bool },
}

/// Asks for the service, when no repository says it.
struct Where {
    address: Entity<InputState>,
    /// The address leads nowhere.
    is_wrong: bool,
    /// On a server that only the user knows.
    unknown: Option<HostedRepo>,
    _event: Subscription,
}

struct InBrowser {
    target: Target,
    /// `None` until the service has given a code.
    invitation: Option<Invitation>,
    failure: Option<String>,
}

struct TokenForm {
    target: Target,
    /// Some services want the address of the account too.
    name: Option<Entity<InputState>>,
    token: Entity<InputState>,
    trying: bool,
    failure: Option<String>,
    _events: Vec<Subscription>,
}

impl TokenForm {
    fn proof(&self, cx: &App) -> Option<Proof> {
        let text = |field: &Entity<InputState>| {
            let text = field.read(cx).value().trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        let token = text(&self.token)?;
        Some(match &self.name {
            Some(name) => Proof::Named {
                name: text(name)?,
                token,
            },
            None => Proof::Token(token),
        })
    }
}

impl EventEmitter<Closed> for SignIn {}

impl SignIn {
    /// Signs in where a repository is.
    pub fn to(
        service: Service,
        repo: HostedRepo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut card = Self::anywhere(window, cx);
        card.go_to(Target { service, repo }, window, cx);
        card
    }

    /// Asks where first.
    pub fn anywhere(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = "https://git.example.com/team/project";
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let event = cx.subscribe_in(&address, window, |card, _, event, window, cx| {
            match (event, &mut card.step) {
                (InputEvent::PressEnter { .. }, _) => card.read_address(window, cx),
                (InputEvent::Change, Step::Where(step)) => {
                    (step.is_wrong, step.unknown) = (false, None);
                    cx.notify();
                }
                _ => {}
            }
        });
        address.update(cx, |address, cx| address.focus(window, cx));
        Self {
            step: Step::Where(Where {
                address,
                is_wrong: false,
                unknown: None,
                _event: event,
            }),
            focus: cx.focus_handle(),
            _work: Task::ready(()),
        }
    }

    /// Signs in where a repository is, once the user has said what runs there.
    pub fn to_unknown(repo: HostedRepo, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut card = Self::anywhere(window, cx);
        if let Step::Where(step) = &mut card.step {
            let address = format!("{}/{}", repo.server, repo.path);
            step.address
                .update(cx, |field, cx| field.set_value(address, window, cx));
            step.unknown = Some(repo);
        }
        card
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self._work = Task::ready(());
        cx.emit(Closed);
    }

    fn read_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Where(step) = &mut self.step else {
            return;
        };
        let repo = HostedRepo::of_address(&step.address.read(cx).value());
        match repo.map(|repo| (repo.service(), repo)) {
            Some((Some(service), repo)) => self.go_to(Target { service, repo }, window, cx),
            Some((None, repo)) => step.unknown = Some(repo),
            None => step.is_wrong = true,
        }
        cx.notify();
    }

    fn go_to(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match program(target.service, &target.repo.server, cx) {
            Some(program) => self.invite(target, &program, window, cx),
            None => self.ask_token(target, window, cx),
        }
    }

    /// Gets a code from the service, then waits until the user has given it in the browser.
    fn invite(
        &mut self,
        target: Target,
        program: &Program,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        self.step = Step::Browser(InBrowser {
            target: target.clone(),
            invitation: None,
            failure: None,
        });
        let browser = Browser::new(program.service, &program.server, &program.id);
        self._work = cx.spawn(async move |this, cx| {
            let signed = match browser {
                Some(Ok(browser)) => wait_for_browser(browser, target, &this, cx).await,
                Some(Err(error)) => Err(error),
                None => Err(ForgeError::Missing),
            };
            if let Err(error) = signed {
                let _ = this.update(cx, |card, cx| card.fail(&error, cx));
            }
        });
        cx.notify();
    }

    fn fail(&mut self, error: &ForgeError, cx: &mut Context<Self>) {
        let failure = Some(match error {
            // The code is too old, which is not the fault of the account.
            ForgeError::SignIn if matches!(self.step, Step::Browser(_)) => {
                t!("forge.sign_in.too_late").into_owned()
            }
            ForgeError::Forbidden if matches!(self.step, Step::Browser(_)) => {
                t!("forge.sign_in.denied").into_owned()
            }
            _ => explain(error),
        });
        match &mut self.step {
            Step::Browser(step) => (step.invitation, step.failure) = (None, failure),
            Step::Token(form) => (form.trying, form.failure) = (false, failure),
            Step::Where(_) | Step::Done { .. } => {}
        }
        cx.notify();
    }

    fn open_browser(&mut self, cx: &mut Context<Self>) {
        if let Step::Browser(InBrowser {
            invitation: Some(invitation),
            ..
        }) = &self.step
        {
            cx.write_to_clipboard(ClipboardItem::new_string(invitation.code.clone()));
            cx.open_url(&invitation.page);
        }
    }

    fn ask_token(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let wants_name = target.service == Service::Bitbucket;
        let name = wants_name.then(|| cx.new(|cx| InputState::new(window, cx)));
        let token = cx.new(|cx| InputState::new(window, cx).masked(true));
        let fields = name.iter().chain([&token]);
        let events = fields.map(|field| {
            cx.subscribe_in(field, window, |card, field, event, window, cx| {
                card.field_changed(field, event, window, cx);
            })
        });
        let events = events.collect();
        let first = name.as_ref().unwrap_or(&token).clone();
        first.update(cx, |field, cx| field.focus(window, cx));
        self._work = Task::ready(());
        self.step = Step::Token(TokenForm {
            target,
            name,
            token,
            trying: false,
            failure: None,
            _events: events,
        });
        cx.notify();
    }

    fn field_changed(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Step::Token(form) = &mut self.step else {
            return;
        };
        match event {
            InputEvent::PressEnter { .. } if *field == form.token => self.try_token(cx),
            InputEvent::PressEnter { .. } => {
                let token = form.token.clone();
                token.update(cx, |token, cx| token.focus(window, cx));
            }
            InputEvent::Change => {
                form.failure = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn try_token(&mut self, cx: &mut Context<Self>) {
        let Step::Token(form) = &mut self.step else {
            return;
        };
        let (Some(proof), false) = (form.proof(cx), form.trying) else {
            return;
        };
        (form.trying, form.failure) = (true, None);
        let target = form.target.clone();
        self._work = cx.spawn(async move |this, cx| {
            if let Err(error) = finish(target, proof, &this, cx).await {
                let _ = this.update(cx, |card, cx| card.fail(&error, cx));
            }
        });
        cx.notify();
    }
}

async fn wait_for_browser(
    browser: Browser,
    target: Target,
    card: &WeakEntity<SignIn>,
    cx: &mut AsyncApp,
) -> Result<(), ForgeError> {
    let asking = browser.clone();
    let invited = cx.background_spawn(async move { asking.invite() }).await?;
    let _ = card.update(cx, |card, cx| {
        if let Step::Browser(step) = &mut card.step {
            step.invitation = Some(invited.clone());
        }
        cx.notify();
    });
    let (mut pace, mut waited) = (invited.pace, Duration::ZERO);
    while waited < invited.lasts {
        cx.background_executor().timer(pace).await;
        waited += pace;
        let (asking, invited) = (browser.clone(), invited.clone());
        let reply = cx.background_spawn(async move { asking.look(&invited) });
        match reply.await {
            Ok(Reply::Signed(session)) => {
                return finish(target, Proof::Browser(session), card, cx).await;
            }
            Ok(Reply::SlowDown) => pace += SLOWER,
            // The network may come back before the code is too old.
            Ok(Reply::NotYet) | Err(ForgeError::Unreachable(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Err(ForgeError::SignIn)
}

/// Asks the service whose account it is, and keeps it.
async fn finish(
    target: Target,
    proof: Proof,
    card: &WeakEntity<SignIn>,
    cx: &mut AsyncApp,
) -> Result<(), ForgeError> {
    let (service, repo, login) = (target.service, target.repo.clone(), proof.login());
    let asked =
        cx.background_spawn(async move { fluxio_forge::open(service, &repo, login)?.account() });
    let account = Account {
        home: home_of(service, &target.repo),
        service: service.code().to_owned(),
        name: asked.await?,
    };
    let is_kept = add(account.clone(), proof, cx).await;
    let _ = card.update(cx, |card, cx| {
        card.step = Step::Done { account, is_kept };
        cx.notify();
    });
    Ok(())
}

impl Render for SignIn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Once its fields are gone, the card itself has the keyboard.
        let has_field = matches!(self.step, Step::Where(_) | Step::Token(_));
        if !has_field && !self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        let content = match &self.step {
            Step::Where(step) => render_where(step, cx),
            Step::Browser(step) => render_browser(step, cx),
            Step::Token(form) => render_token(form, cx),
            Step::Done { account, is_kept } => render_done(account, *is_kept, cx),
        };
        dialog(content, window, cx)
            .track_focus(&self.focus)
            .key_context(DIALOG)
            .on_action(cx.listener(|card, _: &CloseOverlay, _, cx| card.close(cx)))
            .on_key_down(cx.listener(|card, event: &gpui_kit::KeyDownEvent, _, cx| {
                match (&card.step, &*event.keystroke.key) {
                    (Step::Browser(_), "enter") => card.open_browser(cx),
                    (Step::Done { .. }, "enter") => card.close(cx),
                    _ => {}
                }
            }))
    }
}

fn column(heading: impl Into<SharedString>) -> gpui_kit::Div {
    div().flex().flex_col().gap_3().child(title(heading))
}

fn line(id: &'static str, text: impl Into<SharedString>, color: gpui_kit::Hsla) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn field(
    id: &'static str,
    label: impl Into<SharedString>,
    input: &Entity<InputState>,
    cx: &App,
) -> AnyElement {
    let label = label.into();
    let input = Input::new(input).id(id).aria_label(label.clone());
    let muted = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(muted).child(label))
        .child(input.context_menu(edit_menu))
        .into_any_element()
}

fn cancel(cx: &Context<SignIn>) -> AnyElement {
    button(
        "forge-cancel",
        t!("branch.cancel"),
        Look::Plain,
        cx,
        |card: &mut SignIn, _, cx| card.close(cx),
    )
}

fn heading(target: &Target) -> String {
    let name = target.place();
    t!("forge.sign_in.title", name = name).into_owned()
}

fn render_where(step: &Where, cx: &Context<SignIn>) -> AnyElement {
    let theme = cx.theme();
    let known = [Service::GitHub, Service::GitLab].map(|service| {
        let server = match service {
            Service::GitLab => "https://gitlab.com",
            _ => "https://github.com",
        };
        let target = Target {
            service,
            repo: HostedRepo {
                server: server.into(),
                path: String::new(),
            },
        };
        button(
            ("forge-known", service as usize),
            place(server).to_owned(),
            Look::Plain,
            cx,
            move |card: &mut SignIn, window, cx| card.go_to(target.clone(), window, cx),
        )
    });
    let asked = step.unknown.as_ref().map(|repo| {
        let choices = [Service::GitHub, Service::GitLab, Service::Gitea].map(|service| {
            let repo = repo.clone();
            button(
                ("forge-kind", service as usize),
                service.name(),
                Look::Plain,
                cx,
                move |card: &mut SignIn, window, cx| {
                    let repo = repo.clone();
                    card.go_to(Target { service, repo }, window, cx);
                },
            )
        });
        let question = t!("forge.sign_in.which", name = place(&repo.server));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(line("forge-which", question.into_owned(), theme.foreground))
            .child(div().flex().flex_wrap().gap_2().children(choices))
    });
    // Once the question is there, its answer goes on.
    let has_address = !step.address.read(cx).value().trim().is_empty();
    let look = match has_address && step.unknown.is_none() {
        true => Look::Main,
        false => Look::Off,
    };
    column(t!("forge.sign_in.where"))
        .child(div().flex().gap_2().children(known))
        .child(field(
            "forge-address",
            t!("forge.sign_in.address"),
            &step.address,
            cx,
        ))
        .when(step.is_wrong, |card| {
            let wrong = t!("forge.sign_in.wrong_address");
            card.child(line("forge-failure", wrong, theme.danger))
        })
        .children(asked)
        .child(buttons([
            cancel(cx),
            button(
                "forge-next",
                t!("forge.sign_in.next"),
                look,
                cx,
                |card: &mut SignIn, window, cx| card.read_address(window, cx),
            ),
        ]))
        .into_any_element()
}

fn render_browser(step: &InBrowser, cx: &Context<SignIn>) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let name = step.target.place();
    let code = step.invitation.as_ref().map(|invitation| {
        div()
            .id("forge-code")
            .test_support()
            .aria_label(invitation.code.clone())
            .p_4()
            .rounded(zoomed(skin(cx).row_radius))
            .bg(theme.muted)
            .flex()
            .justify_center()
            .text_2xl()
            .font_family(code_font(cx))
            .child(invitation.code.clone())
    });
    let by_token = {
        let target = step.target.clone();
        button(
            "forge-by-token",
            t!("forge.sign_in.by_token"),
            Look::Plain,
            cx,
            move |card: &mut SignIn, window, cx| card.ask_token(target.clone(), window, cx),
        )
    };
    let main = match (&step.invitation, &step.failure) {
        (None, Some(_)) => {
            let target = step.target.clone();
            button(
                "forge-again",
                t!("forge.sign_in.again"),
                Look::Main,
                cx,
                move |card: &mut SignIn, window, cx| card.go_to(target.clone(), window, cx),
            )
        }
        (invitation, _) => button(
            "forge-open",
            t!("forge.sign_in.open", name = name),
            match invitation {
                Some(_) => Look::Main,
                None => Look::Off,
            },
            cx,
            |card: &mut SignIn, _, cx| card.open_browser(cx),
        ),
    };
    let wide = step.target.service == Service::GitHub;
    let failure = step.failure.clone();
    column(heading(&step.target))
        .map(|card| match failure {
            Some(failure) => card.child(line("forge-failure", failure, theme.danger)),
            None => card
                .child(t!("forge.sign_in.give_code", name = name).into_owned())
                .children(code)
                .when(wide, |card| {
                    let text = t!("forge.sign_in.wide");
                    card.child(line("forge-wide", text, muted))
                }),
        })
        .child(buttons([by_token, cancel(cx), main]))
        .into_any_element()
}

fn render_token(form: &TokenForm, cx: &Context<SignIn>) -> AnyElement {
    let theme = cx.theme();
    let (muted, danger) = (theme.muted_foreground, theme.danger);
    let target = &form.target;
    let page = token_page(target.service, &target.repo);
    let rows = rights(target.service).iter().map(|right| {
        let level = match right.writes {
            true => t!("forge.right.write"),
            false => t!("forge.right.read"),
        };
        div()
            .flex()
            .justify_between()
            .gap_4()
            .child(div().min_w_0().child(right.name))
            .child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(level.into_owned()),
            )
    });
    let in_clear = target.repo.server.starts_with("http://");
    let look = match form.proof(cx).is_some() && !form.trying {
        true => Look::Main,
        false => Look::Off,
    };
    let email = t!("forge.sign_in.email");
    column(heading(target))
        .child(t!("forge.sign_in.make_token").into_owned())
        .child(
            div()
                .p_3()
                .rounded(zoomed(skin(cx).row_radius))
                .bg(theme.muted)
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .child(
                    div()
                        .text_color(muted)
                        .child(t!("forge.sign_in.rights").into_owned()),
                )
                .children(rows),
        )
        .child(div().flex().child(button(
            "forge-token-page",
            t!("forge.sign_in.token_page"),
            Look::Plain,
            cx,
            move |_: &mut SignIn, _, cx| cx.open_url(&page),
        )))
        .children(
            form.name
                .as_ref()
                .map(|name| field("forge-email", email, name, cx)),
        )
        .child(field(
            "forge-token",
            t!("forge.sign_in.token"),
            &form.token,
            cx,
        ))
        .when(in_clear, |card| {
            card.child(line("forge-in-clear", t!("ask.login.in_clear"), danger))
        })
        .children(
            form.failure
                .clone()
                .map(|failure| line("forge-failure", failure, danger)),
        )
        .child(buttons([
            cancel(cx),
            button(
                "forge-confirm",
                match form.trying {
                    true => t!("forge.sign_in.trying"),
                    false => t!("forge.sign_in.confirm"),
                },
                look,
                cx,
                |card: &mut SignIn, _, cx| card.try_token(cx),
            ),
        ]))
        .into_any_element()
}

fn render_done(account: &Account, is_kept: bool, cx: &Context<SignIn>) -> AnyElement {
    let theme = cx.theme();
    let kept = match is_kept {
        true => t!("forge.sign_in.kept"),
        false => t!("forge.sign_in.not_kept"),
    };
    let who = t!("forge.sign_in.done", name = account.name);
    column(t!("forge.sign_in.title", name = place(&account.home)))
        .child(line("forge-done", who.into_owned(), theme.success))
        .child(line(
            "forge-kept",
            kept.into_owned(),
            theme.muted_foreground,
        ))
        .child(buttons([button(
            "forge-close",
            t!("settings.keys.done"),
            Look::Main,
            cx,
            |card: &mut SignIn, _, cx| card.close(cx),
        )]))
        .into_any_element()
}
