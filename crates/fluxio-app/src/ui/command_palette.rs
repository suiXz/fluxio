//! The command palette: a field over the window, and what it finds.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::command::{
    Command as CommandList, CommandGroup, CommandItem, CommandState,
};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IndexPath, Sizable};
use gpui_kit::{
    Action, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    HighlightStyle, KeystrokeEvent, MouseButton, SharedString, StyledText, Subscription,
    TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{REPO_VIEW, Search, TogglePalette};
use super::branch_actions::backdrop;
use super::commands::{Command, CommandId, app_commands};
use super::operation_banner::operation_title;
use super::repo_view::RepoView;
use super::workspace::Workspace;
use super::{icons, zoomed};
use crate::model::palette_search::{Target, arrange, search, shown};

const WIDTH: f32 = 600.0;
const TOP: f32 = 72.0;
const LIST_HEIGHT: f32 = 440.0;

/// What a line of the palette does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Run(CommandId),
    /// Searches the commits for what is typed.
    Search(String),
    /// Shows every line of a group.
    Unfold(usize),
}

pub enum PaletteEvent {
    Closed,
    Chosen(Choice),
}

/// Lines of the same kind, as they are searched.
struct Group {
    title: String,
    commands: Vec<Command>,
    targets: Vec<Target>,
}

impl Group {
    fn new(title: String, commands: Vec<Command>) -> Self {
        let target = |command: &Command| {
            Target::new(command.label.clone())
                .or(&command.other_name)
                .disabled(command.reason.is_some())
        };
        Self {
            title,
            targets: commands.iter().map(target).collect(),
            commands,
        }
    }
}

/// A line on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    choice: Choice,
    label: SharedString,
    /// Bytes of the label that were typed.
    letters: Vec<Range<usize>>,
    note: Option<SharedString>,
    reason: Option<SharedString>,
}

/// Lines under a title, if it has one.
struct Section {
    title: Option<String>,
    lines: Vec<Line>,
}

pub struct CommandPalette {
    repo: Option<Entity<RepoView>>,
    state: Entity<CommandState>,
    /// Shown while nothing is typed.
    first: Vec<Group>,
    /// Searched once something is; read then, since what a commit allows takes the whole history.
    all: Vec<Group>,
    unfolded: Vec<usize>,
    typed: String,
    sections: Rc<Vec<Section>>,
    /// The first line that can be used is to be chosen again.
    from_top: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaletteEvent> for CommandPalette {}

impl CommandPalette {
    pub fn new(
        repo: Option<Entity<RepoView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        let this = cx.entity().downgrade();
        let here = window.window_handle();
        // Before the field, which would keep these keys for itself.
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == here {
                let _ = this.update(cx, |palette, cx| palette.on_key(event, window, cx));
            }
        });
        let mut subscriptions = vec![keys];
        if let Some(repo) = &repo {
            // Git may end meanwhile, or the files change.
            subscriptions.push(cx.observe(repo, |palette, _, cx| palette.read_commands(cx)));
        }
        let mut palette = Self {
            repo,
            state,
            first: Vec::new(),
            all: Vec::new(),
            unfolded: Vec::new(),
            typed: String::new(),
            sections: Rc::new(Vec::new()),
            from_top: false,
            _subscriptions: subscriptions,
        };
        palette.read_commands(cx);
        palette
    }

    /// The repository, once it has been read.
    fn ready_repo<'a>(&self, cx: &'a App) -> Option<&'a RepoView> {
        let repo = self.repo.as_ref()?.read(cx);
        repo.snapshot().is_some().then_some(repo)
    }

    /// Lists the commands again, with what keeps each from being used now.
    fn read_commands(&mut self, cx: &mut Context<Self>) {
        let actions = t!("palette.actions").into_owned();
        self.first = match self.ready_repo(cx) {
            Some(repo) => {
                let title = repo.operation().as_ref().map(operation_title);
                vec![
                    Group::new(title.unwrap_or_default(), repo.operation_commands()),
                    Group::new(actions, repo.toolbar_commands()),
                ]
            }
            None => vec![Group::new(actions, app_commands())],
        };
        self.all.clear();
        self.find(cx);
    }

    fn read_all(&self, cx: &App) -> Vec<Group> {
        let mut commands = Vec::new();
        if let Some(repo) = self.ready_repo(cx) {
            commands.extend(repo.operation_commands());
            commands.extend(repo.commands());
        }
        commands.extend(app_commands());
        vec![Group::new(t!("palette.actions").into_owned(), commands)]
    }

    fn on_query(&mut self, typed: &str, cx: &mut Context<Self>) {
        self.typed = typed.trim().to_owned();
        self.unfolded.clear();
        self.from_top = true;
        self.find(cx);
    }

    /// Puts the lines that fit what is typed on screen.
    fn find(&mut self, cx: &mut Context<Self>) {
        let line = |command: &Command, letters| Line {
            choice: Choice::Run(command.id.clone()),
            label: command.label.clone().into(),
            letters,
            note: command.note.clone().map(SharedString::from),
            reason: command.reason.clone().map(SharedString::from),
        };
        let mut sections = Vec::new();
        if self.typed.is_empty() {
            for group in self.first.iter().filter(|g| !g.commands.is_empty()) {
                sections.push(Section {
                    title: Some(group.title.clone()),
                    lines: group.commands.iter().map(|c| line(c, Vec::new())).collect(),
                });
            }
            self.sections = Rc::new(sections);
            cx.notify();
            return;
        }
        if self.all.is_empty() {
            self.all = self.read_all(cx);
        }
        let results: Vec<_> = self
            .all
            .iter()
            .map(|group| search(&group.targets, &self.typed))
            .collect();
        for index in arrange(&results) {
            let (group, results) = (&self.all[index], &results[index]);
            let (count, left) = shown(results.total, self.unfolded.contains(&index));
            let found = results.found.iter().take(count);
            let mut lines: Vec<Line> = found
                .map(|found| line(&group.commands[found.index], found.letters.clone()))
                .collect();
            if left > 0 {
                let label = match left {
                    1 => t!("palette.more.one", count = left),
                    _ => t!("palette.more.other", count = left),
                };
                lines.push(Line {
                    choice: Choice::Unfold(index),
                    label: label.into_owned().into(),
                    letters: Vec::new(),
                    note: None,
                    reason: None,
                });
            }
            sections.push(Section {
                title: Some(group.title.clone()),
                lines,
            });
        }
        if let Some(repo) = self.ready_repo(cx) {
            let label = t!("palette.search_commits", text = self.typed);
            sections.push(Section {
                title: None,
                lines: vec![Line {
                    choice: Choice::Search(self.typed.clone()),
                    label: label.into_owned().into(),
                    letters: Vec::new(),
                    note: None,
                    reason: repo.plan_reason().map(SharedString::from),
                }],
            });
        }
        self.sections = Rc::new(sections);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modified = event.keystroke.modifiers.modified();
        let key = event.keystroke.key.as_str();
        match key {
            "escape" if !modified => cx.emit(PaletteEvent::Closed),
            // The keyboard stays here.
            "tab" => {}
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn choose(&mut self, line: &Line, cx: &mut Context<Self>) {
        match &line.choice {
            Choice::Unfold(group) => {
                self.unfolded.push(*group);
                self.find(cx);
            }
            choice => cx.emit(PaletteEvent::Chosen(choice.clone())),
        }
    }

    /// Chooses the first line that can be used, once the new lines are drawn.
    fn choose_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.from_top) {
            return;
        }
        let mut places = self.sections.iter().enumerate().flat_map(|(section, s)| {
            let lines = s.lines.iter().enumerate();
            lines.map(move |(row, line)| (IndexPath::new(row).section(section), line))
        });
        let first = places.find(|(_, line)| line.reason.is_none());
        let first = first.map(|(place, _)| place);
        let state = self.state.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.set_selected_index(first, window, cx));
        });
    }
}

fn line_at(sections: &[Section], place: IndexPath) -> Option<&Line> {
    sections.get(place.section)?.lines.get(place.row)
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.choose_first(window, cx);
        let mut list = CommandList::new(&self.state)
            .filterable(false)
            .bordered(false)
            .large()
            .max_h(zoomed(LIST_HEIGHT))
            .placeholder(t!("palette.placeholder").into_owned());
        for section in self.sections.iter() {
            let items = section.lines.iter().cloned().map(item);
            let group = CommandGroup::new().items(items);
            list = list.group(match &section.title {
                Some(title) => group.label(title.clone()),
                None => group,
            });
        }
        let (this, lines) = (cx.entity().downgrade(), self.sections.clone());
        let typing = this.clone();
        let shown = self.sections.clone();
        let list = list
            .on_query(move |typed, _, cx| {
                let _ = typing.update(cx, |palette, cx| palette.on_query(typed, cx));
            })
            // The lines drawn with this list: the one seen is the one done.
            .on_confirm(move |place, _, cx| {
                if let Some(line) = line_at(&lines, place) {
                    let _ = this.update(cx, |palette, cx| palette.choose(line, cx));
                }
            })
            .footer(move |state, _, cx| {
                let chosen = state.selected_index();
                footer(chosen.and_then(|place| line_at(&shown, place)), cx)
            });
        let theme = cx.theme();
        div()
            .id("palette-backdrop")
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .px_4()
            .pt(zoomed(TOP))
            .flex()
            .justify_center()
            .items_start()
            .bg(backdrop(cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)),
            )
            .child(
                div()
                    .id("palette")
                    .test_support()
                    .w_full()
                    .max_w(zoomed(WIDTH))
                    .overflow_hidden()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(list),
            )
    }
}

fn item(line: Line) -> CommandItem {
    let spoken = match &line.reason {
        Some(reason) => format!("{} — {reason}", line.label),
        None => line.label.to_string(),
    };
    CommandItem::new()
        .label(spoken)
        .disabled(line.reason.is_some())
        .child(move |window, cx| row(&line, window, cx))
}

/// The icon, the name with the letters found, then what is to know about it.
fn row(line: &Line, window: &Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (icon, action): (Option<IconName>, Option<Box<dyn Action>>) = match &line.choice {
        Choice::Run(id) => (Some(icons::COMMAND), id.action()),
        Choice::Search(_) => (Some(icons::SEARCH), Some(Box::new(Search))),
        Choice::Unfold(_) => (None, None),
    };
    let found = HighlightStyle {
        color: Some(theme.blue),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let marks = line.letters.iter().map(|letters| (letters.clone(), found));
    let label = StyledText::new(line.label.clone()).with_highlights(marks);
    let notes = [&line.note, &line.reason].into_iter().flatten();
    let muted = theme.muted_foreground;
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_none()
                .size_4()
                .flex()
                .items_center()
                .text_color(muted)
                .children(icon.map(|icon| Icon::new(icon).small())),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
        .children(notes.map(|note| {
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(note.clone())
        }))
        .children(
            action.and_then(|action| {
                Kbd::binding_for_action(action.as_ref(), Some(REPO_VIEW), window)
            }),
        )
        .into_any_element()
}

/// The keys that help on the chosen line.
fn footer(line: Option<&Line>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let enter = line.map(|line| match line.choice {
        Choice::Run(_) => t!("palette.key.run"),
        Choice::Search(_) => t!("palette.key.search"),
        Choice::Unfold(_) => t!("palette.key.show"),
    });
    let enter = enter.map(|what| ("↵".to_owned(), what.into_owned()));
    let escape = (
        t!("palette.key.escape").into_owned(),
        t!("palette.key.close").into_owned(),
    );
    let keys: Vec<_> = enter.into_iter().chain([escape]).collect();
    let spoken: Vec<_> = keys
        .iter()
        .map(|(key, what)| format!("{key} {what}"))
        .collect();
    div()
        .id("palette-keys")
        .test_support()
        .aria_label(spoken.join(", "))
        .px_3()
        .py_2()
        .flex()
        .gap_4()
        .border_t_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(theme.muted_foreground)
        .children(keys.into_iter().map(|(key, what)| {
            div()
                .flex()
                .gap_1()
                .child(div().text_color(theme.foreground).child(key))
                .child(what)
        }))
        .into_any_element()
}

/// The palette on screen, and where the keyboard goes back.
pub(super) struct OpenPalette {
    pub(super) view: Entity<CommandPalette>,
    focus: Option<FocusHandle>,
    _events: Subscription,
}

impl Workspace {
    /// Whether the command palette is open.
    pub fn palette(&self) -> Option<&Entity<CommandPalette>> {
        self.palette.as_ref().map(|open| &open.view)
    }

    pub(super) fn on_toggle_palette(
        &mut self,
        _: &TogglePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        let repo = self.active_repo().cloned();
        // A question on screen waits for its answer first.
        let asks = repo
            .as_ref()
            .is_some_and(|repo| repo.read(cx).prompt().is_some());
        if self.setup || self.dialog.is_some() || asks {
            return;
        }
        let focus = window.focused(cx);
        let view = cx.new(|cx| CommandPalette::new(repo, window, cx));
        let events = cx.subscribe_in(&view, window, Self::on_palette_event);
        self.palette = Some(OpenPalette {
            view,
            focus,
            _events: events,
        });
        cx.notify();
    }

    /// Closes the palette and gives the keyboard back.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.palette.take() else {
            return;
        };
        match open.focus {
            Some(focus) => focus.focus(window, cx),
            None => self.take_keyboard(window, cx),
        }
        cx.notify();
    }

    fn on_palette_event(
        &mut self,
        _: &Entity<CommandPalette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Closed first: a window opened by the command then keeps the keyboard.
        self.close_palette(window, cx);
        let PaletteEvent::Chosen(choice) = event else {
            return;
        };
        let repo = self.active_repo().cloned();
        match (choice, repo) {
            (Choice::Run(CommandId::App(command)), _) => {
                window.dispatch_action(command.action(), cx);
            }
            (Choice::Run(CommandId::Repo(command)), Some(repo)) => {
                repo.update(cx, |repo, cx| repo.run_command(command, window, cx));
            }
            (Choice::Search(text), Some(repo)) => {
                repo.update(cx, |repo, cx| repo.search_for(text, window, cx));
            }
            _ => {}
        }
    }
}
