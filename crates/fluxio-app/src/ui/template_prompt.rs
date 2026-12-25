//! The window that writes the template of commit messages.

use std::io::{ErrorKind, Result};
use std::path::PathBuf;

use fluxio_core::{MessageTemplate, TemplateScope};
use fluxio_git::message_template::{FILE, TemplateSetting};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{App, Context, Entity, Subscription, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::ShowTemplate;
use super::branch_actions::{Look, Prompt, button, title};
use super::notifications::home_path;
use super::repo_view::RepoView;
use super::switch::switch;
use super::theme::code_font;
use crate::git_choice::ready_git;
use crate::i18n::edit_menu;

pub struct TemplatePrompt {
    text: Entity<TextareaState>,
    scope: TemplateScope,
    /// What was there when the window opened.
    found: MessageTemplate,
    _events: Subscription,
}

impl TemplatePrompt {
    /// The text of the repository that nothing uses, while no other one is.
    fn offered(&self) -> Option<&str> {
        let offered = self.found.offered.as_deref();
        offered.filter(|_| self.found.used.is_none())
    }

    /// Whether the text is the one that the repository brings, to use as it is.
    fn is_offered(&self, cx: &App) -> bool {
        let is_here = self.scope == TemplateScope::Here;
        let text = self.text.read(cx).value();
        is_here
            && self
                .offered()
                .is_some_and(|offered| offered.trim_end() == text.trim_end())
    }

    /// Where it is written, from the root of the repository or from the home folder.
    fn place(&self, root: &std::path::Path) -> String {
        match &self.found.used {
            Some(used) if used.scope == self.scope => used.file.strip_prefix(root).map_or_else(
                |_| home_path(&used.file),
                |inside| inside.to_string_lossy().into_owned(),
            ),
            _ if self.scope == TemplateScope::Everywhere => format!("~/{FILE}"),
            _ => FILE.to_owned(),
        }
    }

    fn is_empty(&self, cx: &App) -> bool {
        self.text.read(cx).value().trim().is_empty()
    }
}

impl RepoView {
    pub(super) fn on_show_template(
        &mut self,
        _: &ShowTemplate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_template(window, cx);
    }

    pub fn ask_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Small files, read for the window to open complete.
        let found = self.reader.message_template();
        let used = found.used.as_ref();
        let text = match used {
            Some(used) => used.text.clone(),
            None => found.offered.clone(),
        };
        let text = text.unwrap_or_default().trim_end().to_owned();
        let scope = used.map(|used| used.scope).unwrap_or_default();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 14)
                .default_value(text)
        });
        text.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe(&text, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.prompt = Some(Prompt::Template(TemplatePrompt {
            text,
            scope,
            found,
            _events: events,
        }));
        cx.notify();
    }

    fn choose_template_scope(&mut self, scope: TemplateScope, cx: &mut Context<Self>) {
        if let Some(Prompt::Template(prompt)) = &mut self.prompt {
            prompt.scope = scope;
            cx.notify();
        }
    }

    /// Writes the template of the open window; false when it is about something else.
    pub(super) fn confirm_template(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Prompt::Template(prompt)) = &self.prompt else {
            return false;
        };
        if prompt.is_empty(cx) {
            return true;
        }
        let (scope, found) = (prompt.scope, prompt.found.clone());
        let text = prompt.text.read(cx).value().to_string();
        let done = (t!("template.saved"), prompt.place(self.path()));
        self.change_template(
            move |setting| setting.save(&text, scope, &found),
            (done.0.into_owned(), done.1),
            cx,
        );
        true
    }

    /// Git no longer uses the template of the open window.
    fn remove_template(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Template(prompt)) = &self.prompt else {
            return;
        };
        let Some(used) = prompt.found.used.clone() else {
            return;
        };
        let done = (
            t!("template.removed").into_owned(),
            t!("template.file_stays", file = home_path(&used.file)).into_owned(),
        );
        self.change_template(move |setting| setting.remove(used.scope), done, cx);
    }

    /// Changes the template; the window stays open with its text when it cannot be.
    fn change_template(
        &mut self,
        change: impl FnOnce(TemplateSetting) -> Result<()> + Send + 'static,
        (title, text): (String, String),
        cx: &mut Context<Self>,
    ) {
        let root: PathBuf = self.path().to_path_buf();
        let git = ready_git(cx);
        cx.spawn(async move |this, cx| {
            let result = match git.await {
                Some((program, env)) => {
                    let git = program.path.clone();
                    let work = async move { change(TemplateSetting { git, env, root }) };
                    cx.background_spawn(work).await.map_err(Some)
                }
                None => Err(None),
            };
            let _ = this.update(cx, |view, cx| match result {
                Ok(()) => {
                    view.close_prompt(cx);
                    view.announce(title, text, cx);
                    view.read_template(cx);
                    view.read_files_now(cx);
                }
                Err(failure) => {
                    let why = match failure {
                        Some(failure) if failure.kind() == ErrorKind::AlreadyExists => {
                            let file = home_path(std::path::Path::new(&failure.to_string()));
                            t!("template.exists", file = file).into_owned()
                        }
                        Some(failure) => failure.to_string(),
                        None => t!("branch.failed.no_git").into_owned(),
                    };
                    view.show_failure(t!("template.failed").into_owned(), why, cx);
                }
            });
        })
        .detach();
    }
}

pub(super) fn template_card(
    prompt: &TemplatePrompt,
    root: &std::path::Path,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let paragraph = |id: &'static str, text: String| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .text_color(muted)
            .child(text)
    };
    let place = prompt.place(root);
    let note = match (prompt.scope, prompt.is_offered(cx)) {
        (TemplateScope::Here, true) => t!("template.offered", file = place),
        (TemplateScope::Here, false) if place == FILE => t!("template.here_note", file = place),
        _ => t!("template.note", file = place),
    };
    let confirm = match prompt.is_offered(cx) {
        true => t!("template.use"),
        false => t!("template.save"),
    };
    let look = if prompt.is_empty(cx) {
        Look::Off
    } else {
        Look::Main
    };
    let comment = &prompt.found.comment;
    let remove = prompt.found.used.is_some().then(|| {
        button(
            "template-remove",
            t!("template.remove"),
            Look::Plain,
            cx,
            |view, _, cx| view.remove_template(cx),
        )
    });
    card.child(title(t!("template.title")))
        .child(paragraph(
            "prompt-text",
            t!("template.text", mark = comment).into_owned(),
        ))
        .child(
            Textarea::new(&prompt.text)
                .aria_label(t!("template.title"))
                .font_family(code_font(cx))
                .context_menu(edit_menu),
        )
        .child(div().flex().child(switch(
            [
                (
                    "template-here",
                    TemplateScope::Here,
                    t!("template.here").into(),
                ),
                (
                    "template-everywhere",
                    TemplateScope::Everywhere,
                    t!("template.everywhere").into(),
                ),
            ],
            prompt.scope,
            RepoView::choose_template_scope,
            cx,
        )))
        .child(paragraph("template-note", note.into_owned()))
        .child(
            div()
                .pt_1()
                .flex()
                .gap_2()
                .children(remove)
                .child(div().flex_1())
                .child(button(
                    "prompt-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |view, _, cx| view.close_prompt(cx),
                ))
                .child(button(
                    "prompt-confirm",
                    confirm,
                    look,
                    cx,
                    |view, window, cx| view.confirm_prompt(window, cx),
                )),
        )
}
