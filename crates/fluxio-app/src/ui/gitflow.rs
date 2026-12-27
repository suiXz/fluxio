//! GitFlow: preparing a repository for it, and starting one of its branches.

use fluxio_core::{CommitId, FlowKind, GitFlow, GitRef, RefKind};
use fluxio_git::actions::{GitAction, is_branch_name};
use fluxio_git::gitflow::is_prefix;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{App, Context, Entity, Subscription, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::ShowFlow;
use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::repo_view::RepoView;
use crate::i18n::edit_menu;

/// Asks for the names that GitFlow uses here.
pub struct FlowPrompt {
    main: Entity<InputState>,
    develop: Entity<InputState>,
    feature: Entity<InputState>,
    release: Entity<InputState>,
    hotfix: Entity<InputState>,
    tag: Entity<InputState>,
    /// The settings written already, if any.
    before: Option<GitFlow>,
    _events: Vec<Subscription>,
}

/// Asks for the name of a branch of GitFlow to start.
pub struct StartPrompt {
    kind: FlowKind,
    name: Entity<InputState>,
    _events: Subscription,
}

impl FlowPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.main.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The names as they are typed.
    fn typed(&self, cx: &App) -> GitFlow {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        GitFlow {
            main: text(&self.main),
            develop: text(&self.develop),
            feature: text(&self.feature),
            release: text(&self.release),
            hotfix: text(&self.hotfix),
            tag: text(&self.tag),
            is_foreign: false,
        }
    }
}

impl StartPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
    }
}

/// Where a branch of GitFlow is before the repository is prepared.
enum Found {
    Here,
    /// Only on a remote, under this name.
    There(String),
    Nowhere,
}

/// Follows a field of a window: Enter confirms.
fn follow_field(
    field: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> Subscription {
    cx.subscribe_in(
        field,
        window,
        |view, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        },
    )
}

/// What is started, in the current language.
fn start_title(kind: FlowKind) -> String {
    match kind {
        FlowKind::Feature => t!("flow.start.feature"),
        FlowKind::Release => t!("flow.start.release"),
        FlowKind::Hotfix => t!("flow.start.hotfix"),
    }
    .into_owned()
}

impl RepoView {
    /// How GitFlow names its branches, once the repository is prepared for it.
    pub fn flow(&self) -> Option<&GitFlow> {
        let flow = self.snapshot()?.flow.as_deref()?;
        let has = |name| self.local_branch(name).is_some();
        (has(&flow.main) && has(&flow.develop)).then_some(flow)
    }

    pub(super) fn local_branch(&self, name: &str) -> Option<&GitRef> {
        let mut refs = self.snapshot()?.refs.iter();
        refs.find(|r| r.kind == RefKind::LocalBranch && r.name == name)
    }

    fn find_flow_branch(&self, name: &str) -> Found {
        if self.local_branch(name).is_some() {
            return Found::Here;
        }
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        let mut there = refs.iter().filter(|r| match &r.kind {
            RefKind::RemoteBranch { remote } => r.name == format!("{remote}/{name}"),
            _ => false,
        });
        // As the engine chooses.
        let of_origin = there.clone().find(|r| r.name.starts_with("origin/"));
        match of_origin.or_else(|| there.next()) {
            Some(there) => Found::There(there.name.clone()),
            None => Found::Nowhere,
        }
    }

    pub(super) fn on_show_flow(
        &mut self,
        _: &ShowFlow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_flow(window, cx);
    }

    /// Asks for the names of GitFlow, the ones in use if there are.
    pub fn ask_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reason) = self.flow_reason() {
            self.announce(t!("flow.prepare.refused").into_owned(), reason, cx);
            return;
        }
        let before = self.snapshot().and_then(|s| s.flow.as_deref().cloned());
        let names = before.clone().unwrap_or_else(|| GitFlow {
            main: self.guess_main(),
            ..GitFlow::default()
        });
        let mut events = Vec::new();
        let mut field = |value: String| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(value));
            events.push(follow_field(&field, window, cx));
            field
        };
        let prompt = FlowPrompt {
            main: field(names.main),
            develop: field(names.develop),
            feature: field(names.feature),
            release: field(names.release),
            hotfix: field(names.hotfix),
            tag: field(names.tag),
            before,
            _events: events,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::Flow(prompt));
        cx.notify();
    }

    /// The branch of what is released: `main`, `master`, or the default one of a remote.
    fn guess_main(&self) -> String {
        let usual = ["main", "master"];
        let here = usual.iter().find(|name| self.local_branch(name).is_some());
        let remotes = self.snapshot().map_or(&[][..], |s| &s.remotes);
        let default = || remotes.iter().find_map(|r| r.default_branch.clone());
        here.map(|name| name.to_string())
            .or_else(default)
            .unwrap_or_else(|| GitFlow::default().main)
    }

    /// Why the settings of GitFlow cannot be written here.
    pub(super) fn flow_reason(&self) -> Option<String> {
        let snapshot = self.snapshot()?;
        let is_foreign = snapshot.flow.as_ref().is_some_and(|flow| flow.is_foreign);
        let reason = match snapshot.head.target() {
            None => t!("pick.no_commit"),
            Some(_) if is_foreign => t!("flow.why.foreign"),
            Some(_) => return None,
        };
        Some(reason.into_owned())
    }

    /// Why a branch of GitFlow cannot be started.
    pub(super) fn start_reason(&self) -> Option<String> {
        let unprepared = self.flow().is_none();
        unprepared.then(|| t!("flow.why.not_prepared").into_owned())
    }

    /// Why the names typed cannot be used; nothing while one is missing.
    fn flow_error(&self, flow: &GitFlow) -> Option<String> {
        let names = [&flow.main, &flow.develop];
        let prefixes = FlowKind::ALL.map(|kind| flow.prefix(kind));
        if is_incomplete(flow) {
            return None;
        }
        let is_wrong = names.iter().any(|name| !is_branch_name(name))
            || prefixes.iter().any(|prefix| !is_prefix(prefix))
            || !is_prefix(&flow.tag);
        if is_wrong {
            return Some(t!("branch.invalid_name").into_owned());
        }
        if flow.main == flow.develop {
            return Some(t!("flow.prepare.same_branch").into_owned());
        }
        let [feature, release, hotfix] = prefixes;
        if feature == release || release == hotfix || hotfix == feature {
            return Some(t!("flow.prepare.same_prefix").into_owned());
        }
        let missing = matches!(self.find_flow_branch(&flow.main), Found::Nowhere);
        missing.then(|| t!("flow.prepare.no_branch", name = flow.main).into_owned())
    }

    pub(super) fn prompted_flow(&self, prompt: &FlowPrompt, cx: &App) -> Option<GitAction> {
        let flow = prompt.typed(cx);
        let is_ready = !is_incomplete(&flow) && self.flow_error(&flow).is_none();
        // The same settings are still written when a branch is missing.
        let changes = prompt.before.as_ref() != Some(&flow) || self.flow().is_none();
        (is_ready && changes).then_some(GitAction::PrepareFlow { flow })
    }

    /// What preparing will do to the branches.
    fn flow_note(&self, flow: &GitFlow) -> String {
        let develop = &flow.develop;
        let mut notes = Vec::new();
        if let Found::There(there) = self.find_flow_branch(&flow.main) {
            notes.push(t!(
                "flow.prepare.from_remote",
                name = flow.main,
                from = there
            ));
        }
        notes.push(match self.find_flow_branch(develop) {
            Found::Here => t!("flow.prepare.exists", name = develop),
            Found::There(there) => t!("flow.prepare.from_remote", name = develop, from = there),
            Found::Nowhere => t!("flow.prepare.new", name = develop, from = flow.main),
        });
        notes.push(t!("flow.prepare.settings"));
        notes.join(" ")
    }

    /// Asks for the name of a new branch of GitFlow.
    pub fn ask_start_flow(&mut self, kind: FlowKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.flow().is_none() {
            return;
        }
        let example = match kind {
            FlowKind::Feature => t!("flow.example.feature"),
            FlowKind::Release => t!("flow.example.release"),
            FlowKind::Hotfix => t!("flow.example.hotfix"),
        };
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(example));
        let prompt = StartPrompt {
            kind,
            _events: follow_field(&name, window, cx),
            name,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::StartFlow(prompt));
        cx.notify();
    }

    /// The whole name of the branch to start, and why it cannot be used.
    fn started_branch(&self, prompt: &StartPrompt, cx: &App) -> Option<(String, Option<String>)> {
        let typed = prompt.name.read(cx).value().trim().to_owned();
        let name = format!("{}{typed}", self.flow()?.prefix(prompt.kind));
        let error = match () {
            _ if typed.is_empty() => None,
            _ if !is_branch_name(&name) => Some(t!("branch.invalid_name")),
            _ if self.local_branch(&name).is_some() => Some(t!("branch.name_taken", name = name)),
            _ => None,
        };
        Some((name, error.map(|error| error.into_owned())))
    }

    pub(super) fn prompted_start(&self, prompt: &StartPrompt, cx: &App) -> Option<GitAction> {
        let (branch, error) = self.started_branch(prompt, cx)?;
        let is_empty = prompt.name.read(cx).value().trim().is_empty();
        let start = self.flow()?.start(prompt.kind);
        let at = self.local_branch(start)?.target.clone();
        (error.is_none() && !is_empty).then_some(GitAction::Create {
            branch,
            at,
            switch: true,
        })
    }

    /// What is said of a new branch that starts a part of GitFlow.
    pub(super) fn started_message(&self, branch: &str, at: &CommitId) -> Option<(String, String)> {
        let flow = self.flow()?;
        let (kind, _) = flow.part_of(branch)?;
        let start = flow.start(kind);
        if &self.local_branch(start)?.target != at {
            return None;
        }
        let title = match kind {
            FlowKind::Feature => t!("flow.done.start_feature"),
            FlowKind::Release => t!("flow.done.start_release"),
            FlowKind::Hotfix => t!("flow.done.start_hotfix"),
        };
        let text = t!("flow.done.start_text", name = branch, from = start);
        Some((title.into_owned(), text.into_owned()))
    }
}

/// Whether a name that has to be there is not typed; tags may go without a prefix.
fn is_incomplete(flow: &GitFlow) -> bool {
    let names = [&flow.main, &flow.develop].map(String::as_str);
    let prefixes = FlowKind::ALL.map(|kind| flow.prefix(kind));
    names.iter().chain(&prefixes).any(|name| name.is_empty())
}

/// A line of text under the title of a window.
pub(super) fn note(text: String, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("prompt-text")
        .test_support()
        .aria_label(text.clone())
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

pub(super) fn error_line(error: String, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("flow-error")
        .test_support()
        .aria_label(error.clone())
        .text_xs()
        .text_color(cx.theme().danger)
        .child(error)
}

/// Cancel, then what the window does.
pub(super) fn answers(
    confirm: String,
    ready: bool,
    cx: &Context<RepoView>,
) -> impl IntoElement + use<> {
    let look = if ready { Look::Main } else { Look::Off };
    buttons([
        button(
            "prompt-cancel",
            t!("branch.cancel"),
            Look::Plain,
            cx,
            |view, _, cx| view.close_prompt(cx),
        ),
        button("prompt-confirm", confirm, look, cx, |view, window, cx| {
            view.confirm_prompt(window, cx)
        }),
    ])
}

/// The window that prepares GitFlow, or changes its settings.
pub(super) fn flow_card(
    view: &RepoView,
    prompt: &FlowPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let flow = prompt.typed(cx);
    let error = view.flow_error(&flow);
    let ready = view.prompted_flow(prompt, cx).is_some();
    let is_new = view.flow().is_none();
    let (heading, confirm) = match is_new {
        true => (t!("flow.prepare.title"), t!("flow.prepare.confirm")),
        false => (t!("flow.settings.title"), t!("flow.settings.confirm")),
    };
    let muted = cx.theme().muted_foreground;
    let field = |id: &'static str, label: String, field: &Entity<InputState>| {
        let input = Input::new(field).id(id).aria_label(label.clone());
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(muted).child(label))
            .child(input.context_menu(edit_menu))
    };
    let row = || div().flex().gap_3();
    let text = view.flow_note(&flow);
    card.child(title(heading))
        .when(error.is_none() && !is_incomplete(&flow), |card| {
            card.child(note(text, cx))
        })
        .child(
            row()
                .child(field(
                    "flow-main",
                    t!("flow.name.main").into(),
                    &prompt.main,
                ))
                .child(field(
                    "flow-develop",
                    t!("flow.name.develop").into(),
                    &prompt.develop,
                )),
        )
        .child(
            row()
                .child(field(
                    "flow-feature",
                    t!("flow.group.feature").into(),
                    &prompt.feature,
                ))
                .child(field(
                    "flow-release",
                    t!("flow.group.release").into(),
                    &prompt.release,
                )),
        )
        .child(
            row()
                .child(field(
                    "flow-hotfix",
                    t!("flow.group.hotfix").into(),
                    &prompt.hotfix,
                ))
                .child(field("flow-tag", t!("flow.name.tag").into(), &prompt.tag)),
        )
        .children(error.map(|error| error_line(error, cx)))
        .child(answers(confirm.into(), ready, cx))
}

/// The window that starts a branch.
pub(super) fn start_card(
    view: &RepoView,
    prompt: &StartPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let ready = view.prompted_start(prompt, cx).is_some();
    let (name, error) = view.started_branch(prompt, cx).unwrap_or_default();
    let start = view.flow().map(|flow| flow.start(prompt.kind).to_owned());
    let text = t!(
        "flow.start.text",
        name = name,
        from = start.unwrap_or_default()
    );
    card.child(title(start_title(prompt.kind)))
        .child(
            Input::new(&prompt.name)
                .id("flow-start-name")
                .aria_label(t!("flow.start.name"))
                .context_menu(edit_menu),
        )
        .child(note(text.into_owned(), cx))
        .children(error.map(|error| error_line(error, cx)))
        .child(answers(t!("flow.start.confirm").into(), ready, cx))
}
