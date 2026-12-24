//! The name and the email address put on commits, read from git and written back to it.

use fluxio_git::identity::{Identity, UserConfig};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, SharedString, Subscription, Task, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use crate::git_choice::{KnownGits, current_git, find_gits, ready_git};
use crate::i18n::{edit_menu, explain_git_problem};

pub struct IdentityForm {
    name: Entity<InputState>,
    email: Entity<InputState>,
    /// What git has; `None` until it was asked.
    known: Option<Identity>,
    failure: Option<String>,
    reading: bool,
    _events: [Subscription; 3],
}

/// Return was pressed in a field.
pub struct IdentityTyped;

impl EventEmitter<IdentityTyped> for IdentityForm {}

impl IdentityForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let [name, email] = [(); 2].map(|()| cx.new(|cx| InputState::new(window, cx)));
        let typed =
            |_: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    cx.emit(IdentityTyped);
                }
            };
        let events = [
            cx.subscribe(&name, typed),
            cx.subscribe(&email, typed),
            // Git may be found, or installed, while the form is there.
            cx.observe_global_in::<KnownGits>(window, Self::read),
        ];
        let mut form = Self {
            name,
            email,
            known: None,
            failure: None,
            reading: false,
            _events: events,
        };
        find_gits(cx);
        form.read(window, cx);
        form
    }

    /// Asks git once, as soon as there is one.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading || self.known.is_some() || current_git(cx).is_none() {
            return;
        }
        self.reading = true;
        let git = ready_git(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let config = UserConfig {
                program: program.path,
                env,
            };
            let known = cx.background_spawn(async move { config.identity() }).await;
            let _ = this.update_in(cx, |form, window, cx| {
                form.known = Some(known);
                form.reset(window, cx);
            });
        })
        .detach();
    }

    /// Shows again what git has.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone().unwrap_or_default();
        self.failure = None;
        for (input, text) in [(&self.name, known.name), (&self.email, known.email)] {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        cx.notify();
    }

    pub fn known(&self) -> Option<&Identity> {
        self.known.as_ref()
    }

    /// Whether git was asked, and lacks one of them.
    pub fn is_needed(&self) -> bool {
        self.known
            .as_ref()
            .is_some_and(|known| !known.is_complete())
    }

    /// Writes what was typed; gives whether git accepted it.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let typed = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let identity = Identity {
            name: typed(&self.name),
            email: typed(&self.email),
        };
        let unchanged = self.known.as_ref() == Some(&identity);
        if unchanged || identity == Identity::default() {
            return Task::ready(true);
        }
        let git = ready_git(cx);
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return true;
            };
            let config = UserConfig {
                program: program.path,
                env,
            };
            let written = cx.background_spawn(async move {
                let written = config.set_identity(&identity);
                (written, config.identity())
            });
            let (written, known) = written.await;
            let accepted = written.is_ok();
            let _ = this.update(cx, |form, cx| {
                form.known = Some(known);
                form.failure = written.err().map(|failure| match &failure.problem {
                    Some(problem) => explain_git_problem(problem),
                    None => failure.message,
                });
                cx.notify();
            });
            accepted
        })
    }
}

impl Render for IdentityForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let field = |id: &'static str, title: SharedString, input: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(title))
                .child(Input::new(input).id(id).context_menu(edit_menu))
        };
        let name = t!("identity.name").into_owned().into();
        let email = t!("identity.email").into_owned().into();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("identity-name", name, &self.name))
                    .child(field("identity-email", email, &self.email)),
            )
            .children(self.failure.clone().map(|failure| {
                let text = format!("{}\n{failure}", t!("identity.failed"));
                div()
                    .id("identity-failure")
                    .test_support()
                    .aria_label(text.clone())
                    .text_xs()
                    .text_color(danger)
                    .child(text)
            }))
    }
}
