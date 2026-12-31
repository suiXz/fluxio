//! The command palette: a field over the window, and what it finds.

use std::ops::Range;
use std::rc::Rc;

use fluxio_core::{GitRef, RefKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{
    Command as CommandList, CommandGroup, CommandItem, CommandState,
};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IndexPath, Sizable};
use gpui_kit::{
    Action, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    HighlightStyle, KeystrokeEvent, MouseButton, SharedString, StyledText, Subscription, Task,
    TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{Search, TogglePalette};
use super::branch_actions::backdrop;
use super::commands::{Command, CommandId, RepoCommand, app_commands};
use super::favorites::{FavoriteCommand, Favorites};
use super::file_commands::{FileAction, FileApps, FileList};
use super::operation_banner::operation_title;
use super::ref_commands::{BranchChoice, RefAction};
use super::repo_view::RepoView;
use super::shortcuts::{written, written_for};
use super::theme::skin;
use super::workspace::Workspace;
use super::{icons, zoomed};
use crate::model::palette_search::{SHOWN, Target, arrange, search, shown};

const WIDTH: f32 = 600.0;
const TOP: f32 = 72.0;
const LIST_HEIGHT: f32 = 440.0;
/// Commands kept for an empty field.
const RECENT: usize = 5;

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
    Chosen {
        choice: Choice,
        /// What an empty field offers later.
        recent: Option<Box<CommandId>>,
    },
}

/// A list opened from a line, in place of everything.
enum PageKind {
    /// The actions of a branch or a tag.
    Ref(GitRef),
    /// The actions of a file.
    File(String),
    /// The branches an action can be done with.
    Ask(BranchChoice),
}

struct Page {
    kind: PageKind,
    title: String,
    /// What was typed before it opened.
    before: String,
}

/// Lines of the same kind, as they are searched.
struct Group {
    title: String,
    /// Names the lines left out.
    more: fn(usize) -> String,
    commands: Vec<Command>,
    targets: Vec<Target>,
}

fn more_actions(count: usize) -> String {
    match count {
        1 => t!("palette.more.one", count = count),
        _ => t!("palette.more.other", count = count),
    }
    .into_owned()
}

fn more_refs(count: usize) -> String {
    match count {
        1 => t!("palette.more_refs.one", count = count),
        _ => t!("palette.more_refs.other", count = count),
    }
    .into_owned()
}

impl Group {
    fn new(title: String, commands: Vec<Command>) -> Self {
        let target = |command: &Command| {
            let target = Target::new(command.label.clone())
                .or(&command.other_name)
                .disabled(command.reason.is_some());
            // Only a branch, a tag or a file is called by its label alone.
            match command.label == command.other_name {
                true => target,
                false => target.sentence(),
            }
        };
        Self {
            title,
            more: more_actions,
            targets: commands.iter().map(target).collect(),
            commands,
        }
    }

    /// Greys a line, now that it is known not to do.
    fn refuse(&mut self, id: &CommandId, reason: &str) {
        for command in self.commands.iter_mut().filter(|c| c.id == *id) {
            command.reason = Some(reason.to_owned());
        }
        let commands = std::mem::take(&mut self.commands);
        let title = std::mem::take(&mut self.title);
        *self = Self {
            more: self.more,
            ..Self::new(title, commands)
        };
    }
}

fn more_favorites(count: usize) -> String {
    match count {
        1 => t!("palette.more_favorites.one", count = count),
        _ => t!("palette.more_favorites.other", count = count),
    }
    .into_owned()
}

fn more_files(count: usize) -> String {
    match count {
        1 => t!("palette.more_files.one", count = count),
        _ => t!("palette.more_files.other", count = count),
    }
    .into_owned()
}

/// A line on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    choice: Choice,
    icon: Option<IconName>,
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
    /// Searched after the groups; none until the repository has been read.
    files: Option<FileList>,
    apps: FileApps,
    _reading: Option<Task<()>>,
    /// Chosen before in this repository, the last one first.
    recent: Vec<CommandId>,
    favorites: Favorites,
    page: Option<Page>,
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
        recent: Vec<CommandId>,
        favorites: Favorites,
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
            files: None,
            apps: FileApps::find(cx),
            _reading: None,
            recent,
            favorites,
            page: None,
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
        self.follow_page(cx);
        self.read_files(cx);
        self.first = match self.ready_repo(cx) {
            Some(repo) if self.page.is_some() => self.page_groups(repo),
            Some(repo) => {
                let recent = self.recent.iter().filter_map(|id| command_again(repo, id));
                let title = repo.operation().as_ref().map(operation_title);
                vec![
                    Group::new(title.unwrap_or_default(), repo.operation_commands()),
                    self.favorite_group(SHOWN),
                    Group::new(t!("palette.recent").into_owned(), recent.collect()),
                    Group::new(actions, repo.toolbar_commands()),
                ]
            }
            None => vec![
                self.favorite_group(SHOWN),
                Group::new(actions, app_commands()),
            ],
        };
        self.all.clear();
        self.find(cx);
    }

    /// The first favorites, by the name of their folder.
    fn favorite_group(&self, count: usize) -> Group {
        let commands = self.favorites.to_open().into_iter().take(count);
        Group {
            more: more_favorites,
            ..Group::new(t!("palette.favorites").into_owned(), commands.collect())
        }
    }

    /// Lists the files in the background, once.
    fn read_files(&mut self, cx: &mut Context<Self>) {
        if self._reading.is_some() {
            return;
        }
        let Some(reading) = self.ready_repo(cx).map(RepoView::file_reading) else {
            return;
        };
        let task = cx.background_spawn(async move { reading.read() });
        self._reading = Some(cx.spawn(async move |this, cx| {
            // Without the list, everything else can still be asked.
            let Ok(files) = task.await else {
                return;
            };
            let _ = this.update(cx, |palette, cx| {
                palette.files = Some(files);
                if !palette.typed.is_empty() {
                    palette.from_top = true;
                    palette.find(cx);
                }
            });
        }));
    }

    fn read_all(&self, cx: &App) -> Vec<Group> {
        let repo = self.ready_repo(cx);
        if let Some(repo) = repo.filter(|_| self.page.is_some()) {
            return self.page_groups(repo);
        }
        let mut commands = Vec::new();
        if let Some(repo) = repo {
            commands.extend(repo.operation_commands());
            commands.extend(repo.commands());
        }
        commands.extend(self.favorites.to_change());
        commands.extend(app_commands());
        let refs = repo.map(RepoView::reveal_commands).unwrap_or_default();
        vec![
            self.favorite_group(usize::MAX),
            Group::new(t!("palette.actions").into_owned(), commands),
            Group {
                more: more_refs,
                ..Group::new(t!("palette.refs").into_owned(), refs)
            },
        ]
    }

    fn page_groups(&self, repo: &RepoView) -> Vec<Group> {
        let Some(page) = &self.page else {
            return Vec::new();
        };
        let (title, commands) = match &page.kind {
            PageKind::Ref(git_ref) => {
                let commands = repo.ref_commands(git_ref).into_iter().flatten().collect();
                (t!("palette.actions"), commands)
            }
            PageKind::File(path) => (t!("palette.actions"), repo.file_commands(path, &self.apps)),
            PageKind::Ask(choice) => (t!("palette.branches"), repo.branch_choices(*choice)),
        };
        vec![Group::new(title.into_owned(), commands)]
    }

    /// Finds the branch of the page again: it may have moved, or be gone.
    fn follow_page(&mut self, cx: &App) {
        let Some(PageKind::Ref(git_ref)) = self.page.as_ref().map(|page| &page.kind) else {
            return;
        };
        let snapshot = self.ready_repo(cx).and_then(RepoView::snapshot);
        let mut refs = snapshot.iter().flat_map(|s| &s.refs);
        let now = refs.find(|r| r.full_name == git_ref.full_name).cloned();
        match (now, &mut self.page) {
            (Some(now), Some(page)) => page.kind = PageKind::Ref(now),
            _ => self.page = None,
        }
    }

    fn open_page(
        &mut self,
        kind: PageKind,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = std::mem::take(&mut self.typed);
        self.page = Some(Page {
            kind,
            title,
            before,
        });
        self.turn(window, cx);
    }

    /// Back to everything, with what was typed.
    fn leave_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.page.take() {
            self.typed = page.before;
            self.turn(window, cx);
        }
    }

    /// Lists again what the page changes, and writes the text that goes with it.
    fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unfolded.clear();
        self.from_top = true;
        self.read_commands(cx);
        let (state, typed) = (self.state.clone(), self.typed.clone());
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.set_query(typed, window, cx));
        });
    }

    fn on_query(&mut self, typed: &str, cx: &mut Context<Self>) {
        self.typed = typed.trim().to_owned();
        self.unfolded.clear();
        self.from_top = true;
        self.find(cx);
    }

    /// Puts the lines that fit what is typed on screen.
    fn find(&mut self, cx: &mut Context<Self>) {
        let asks = matches!(&self.page, Some(page) if matches!(page.kind, PageKind::Ask(_)));
        let line = |command: &Command, letters| Line {
            choice: Choice::Run(command.id.clone()),
            icon: Some(match &command.id {
                CommandId::Repo(RepoCommand::Ref(r, RefAction::Reveal)) => match r.kind {
                    RefKind::Tag => icons::TAG,
                    _ => icons::BRANCH,
                },
                CommandId::Repo(RepoCommand::File(_, FileAction::Show)) => icons::FILE,
                CommandId::Favorite(_) => icons::FAVORITE,
                _ if asks => icons::BRANCH,
                _ => icons::COMMAND,
            }),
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
        let mut results: Vec<_> = self
            .all
            .iter()
            .map(|group| search(&group.targets, &self.typed))
            .collect();
        // A page has nothing else to show.
        let whole = self.page.is_some();
        let repo = self.ready_repo(cx);
        let files = self.files.as_ref().filter(|_| !whole);
        results.extend(files.map(|files| search(&files.targets, &self.typed)));
        for index in arrange(&results) {
            let results = &results[index];
            let (count, left) = shown(results.total, whole || self.unfolded.contains(&index));
            let found = results.found.iter().take(count);
            let (title, more, mut lines) = match (self.all.get(index), files, repo) {
                (Some(group), ..) => {
                    let lines = found.map(|f| line(&group.commands[f.index], f.letters.clone()));
                    (group.title.clone(), group.more, lines.collect::<Vec<_>>())
                }
                (None, Some(files), Some(repo)) => {
                    let lines = found.map(|f| {
                        let path = files.targets[f.index].label();
                        line(
                            &repo.file_command(path, FileAction::Show),
                            f.letters.clone(),
                        )
                    });
                    let more: fn(usize) -> String = more_files;
                    (t!("palette.files").into_owned(), more, lines.collect())
                }
                _ => continue,
            };
            if left > 0 {
                lines.push(Line {
                    choice: Choice::Unfold(index),
                    icon: None,
                    label: more(left).into(),
                    letters: Vec::new(),
                    note: None,
                    reason: None,
                });
            }
            sections.push(Section {
                title: Some(title),
                lines,
            });
        }
        if let Some(repo) = repo.filter(|_| !whole) {
            let label = t!("palette.search_commits", text = self.typed);
            sections.push(Section {
                title: None,
                lines: vec![Line {
                    choice: Choice::Search(self.typed.clone()),
                    icon: Some(icons::SEARCH),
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
        let modifiers = event.keystroke.modifiers;
        let modified = modifiers.modified();
        match event.keystroke.key.as_str() {
            "escape" if !modified => match self.page.is_some() {
                true => self.leave_page(window, cx),
                false => cx.emit(PaletteEvent::Closed),
            },
            "backspace" if self.page.is_some() && self.state.read(cx).query(cx).is_empty() => {
                self.leave_page(window, cx);
            }
            "enter" if modifiers.secondary(cx) => {
                let command = self.chosen(cx).and_then(|line| self.second(line, cx));
                if let Some(command) = command.filter(|c| c.reason.is_none()) {
                    self.finish(Choice::Run(command.id), cx);
                }
            }
            // The keyboard stays here, even when there is nothing to open.
            "tab" => {
                let opened = self.chosen(cx).and_then(|line| self.opens(line));
                if let Some((page, title)) = opened.filter(|_| !modified) {
                    self.open_page(page, title, window, cx);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn choose(&mut self, line: &Line, window: &mut Window, cx: &mut Context<Self>) {
        match &line.choice {
            Choice::Unfold(group) => {
                self.unfolded.push(*group);
                self.find(cx);
            }
            Choice::Run(CommandId::Repo(RepoCommand::AskBranch(choice))) => {
                let title = line.label.to_string();
                self.open_page(PageKind::Ask(*choice), title, window, cx);
            }
            Choice::Run(id) => {
                let reason = self.ready_repo(cx).and_then(|repo| repo.late_reason(id));
                let Some(reason) = reason else {
                    return self.finish(line.choice.clone(), cx);
                };
                for group in self.first.iter_mut().chain(&mut self.all) {
                    group.refuse(id, &reason);
                }
                self.find(cx);
            }
            Choice::Search(_) => self.finish(line.choice.clone(), cx),
        }
    }

    fn finish(&self, choice: Choice, cx: &mut Context<Self>) {
        let recent = match (&choice, self.page.as_ref().map(|page| &page.kind)) {
            // The branch may not do the next time: it is asked again.
            (Choice::Run(CommandId::Repo(RepoCommand::Pick(_))), Some(PageKind::Ask(ask))) => {
                Some(CommandId::Repo(RepoCommand::AskBranch(*ask)))
            }
            (Choice::Run(id), _) => Some(id.clone()),
            _ => None,
        };
        let recent = recent.map(Box::new);
        cx.emit(PaletteEvent::Chosen { choice, recent });
    }

    fn chosen(&self, cx: &App) -> Option<&Line> {
        line_at(&self.sections, self.state.read(cx).selected_index()?)
    }

    /// The page ⇥ opens, and its title.
    fn opens(&self, line: &Line) -> Option<(PageKind, String)> {
        let Choice::Run(CommandId::Repo(command)) = &line.choice else {
            return None;
        };
        let page = match command {
            _ if self.page.is_some() => return None,
            RepoCommand::Ref(r, _) => (PageKind::Ref(r.clone()), r.name.clone()),
            RepoCommand::File(path, _) => (PageKind::File(path.clone()), path.clone()),
            _ => return None,
        };
        Some(page)
    }

    /// What ⌘↵, or Ctrl+↵, does.
    fn second(&self, line: &Line, cx: &App) -> Option<Command> {
        let Choice::Run(CommandId::Repo(command)) = &line.choice else {
            return None;
        };
        let repo = self.ready_repo(cx)?;
        match command {
            RepoCommand::Ref(git_ref, RefAction::Reveal) => {
                Some(repo.ref_command(git_ref, repo.main_ref_action(git_ref)))
            }
            RepoCommand::File(path, FileAction::Show) => {
                let edit = repo.edit_action(path, &self.apps)?;
                Some(repo.file_command(path, edit))
            }
            _ => None,
        }
    }

    /// The keys that help on a line, with what they do.
    fn keys(&self, line: Option<&Line>, cx: &App) -> Vec<(String, String)> {
        let mut keys = Vec::new();
        if let Some(line) = line {
            let enter = match &line.choice {
                Choice::Run(CommandId::Repo(RepoCommand::Ref(_, RefAction::Reveal))) => {
                    t!("palette.key.reveal")
                }
                Choice::Run(CommandId::Repo(RepoCommand::File(path, FileAction::Show))) => {
                    let repo = self.ready_repo(cx);
                    match repo.is_some_and(|repo| repo.is_committed(path)) {
                        true => t!("palette.key.history"),
                        false => t!("palette.key.diff"),
                    }
                }
                Choice::Run(CommandId::Favorite(FavoriteCommand::Open(_))) => {
                    t!("palette.key.open")
                }
                Choice::Run(_) => t!("palette.key.run"),
                Choice::Search(_) => t!("palette.key.search"),
                Choice::Unfold(_) => t!("palette.key.show"),
            };
            keys.push(("↵".to_owned(), enter.into_owned()));
            let second = self.second(line, cx).filter(|c| c.reason.is_none());
            if let Some(command) = second {
                let what = match command.id {
                    CommandId::Repo(RepoCommand::Ref(_, RefAction::GoToWorktree)) => {
                        t!("palette.key.go_to_worktree")
                    }
                    CommandId::Repo(RepoCommand::File(..)) => t!("palette.key.edit"),
                    _ => t!("palette.key.checkout"),
                };
                keys.push((written("secondary-enter", cx), what.into_owned()));
            }
            if self.opens(line).is_some() {
                keys.push(("⇥".to_owned(), t!("palette.key.actions").into_owned()));
            }
        }
        let escape = match self.page.is_some() {
            true => t!("palette.key.back"),
            false => t!("palette.key.close"),
        };
        keys.push((t!("palette.key.escape").into_owned(), escape.into_owned()));
        keys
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

/// A command chosen before, if it can still be used.
fn command_again(repo: &RepoView, id: &CommandId) -> Option<Command> {
    match id {
        CommandId::App(_) => app_commands().into_iter().find(|c| c.id == *id),
        CommandId::Repo(id) => repo.command_again(id),
        CommandId::Favorite(_) => None,
    }
}

/// Whether two choices are the same one, wherever the branch is now.
fn is_same(a: &CommandId, b: &CommandId) -> bool {
    match (a, b) {
        (CommandId::Repo(RepoCommand::Ref(a, does)), CommandId::Repo(RepoCommand::Ref(b, did))) => {
            a.full_name == b.full_name && does == did
        }
        _ => a == b,
    }
}

fn line_at(sections: &[Section], place: IndexPath) -> Option<&Line> {
    sections.get(place.section)?.lines.get(place.row)
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.choose_first(window, cx);
        let placeholder = match self.page.as_ref().map(|page| &page.kind) {
            None => t!("palette.placeholder"),
            Some(PageKind::Ref(_) | PageKind::File(_)) => t!("palette.action_placeholder"),
            Some(PageKind::Ask(_)) => t!("palette.branch_placeholder"),
        };
        let mut list = CommandList::new(&self.state)
            .filterable(false)
            .bordered(false)
            // Inside the border of its card.
            .rounded(zoomed(skin(cx).card_radius - 1.))
            .large()
            .max_h(zoomed(LIST_HEIGHT))
            .placeholder(placeholder.into_owned());
        if let Some(page) = &self.page {
            let title = page.title.clone();
            list = list.header(move |_, _, cx| crumb(&title, cx));
        }
        for section in self.sections.iter() {
            let items = section.lines.iter().cloned().map(item);
            let group = CommandGroup::new().items(items);
            list = list.group(match &section.title {
                Some(title) => group.label(title.clone()),
                None => group,
            });
        }
        let (this, lines) = (cx.entity().downgrade(), self.sections.clone());
        let (typing, helped) = (this.clone(), this.clone());
        let shown = self.sections.clone();
        let list = list
            .on_query(move |typed, _, cx| {
                let _ = typing.update(cx, |palette, cx| palette.on_query(typed, cx));
            })
            // The lines drawn with this list: the one seen is the one done.
            .on_confirm(move |place, window, cx| {
                if let Some(line) = line_at(&lines, place) {
                    let _ = this.update(cx, |palette, cx| palette.choose(line, window, cx));
                }
            })
            .footer(move |state, _, cx| {
                let chosen = state.selected_index();
                let line = chosen.and_then(|place| line_at(&shown, place));
                let palette = helped.upgrade();
                footer(palette.map(|p| p.read(cx).keys(line, cx)), cx)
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
                    .rounded(zoomed(skin(cx).card_radius))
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
        .child(move |_, cx| row(&line, cx))
}

/// The icon, the name with the letters found, then what is to know about it.
fn row(line: &Line, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let action: Option<Box<dyn Action>> = match &line.choice {
        Choice::Run(id) => id.action(),
        Choice::Search(_) => Some(Box::new(Search)),
        Choice::Unfold(_) => None,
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
                .children(line.icon.map(|icon| Icon::new(icon).small())),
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
            action
                .and_then(|action| written_for(action.as_ref(), cx))
                .map(Kbd::label),
        )
        .into_any_element()
}

/// What the page is about, over its field.
fn crumb(title: &str, cx: &App) -> AnyElement {
    div()
        .id("palette-page")
        .test_support()
        .aria_label(title.to_owned())
        .px_3()
        .pt_2()
        .truncate()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(format!("{title} ›"))
        .into_any_element()
}

/// The keys that help on the chosen line.
fn footer(keys: Option<Vec<(String, String)>>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let keys = keys.unwrap_or_default();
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
        if self.setup.is_some() || self.dialog.is_some() || self.has_question(cx) {
            return;
        }
        let repo = self.active_repo().cloned();
        let focus = window.focused(cx);
        let path = repo.as_ref().map(|repo| repo.read(cx).path().to_owned());
        let recent = path.and_then(|path| self.recent_commands.get(&path));
        let recent = recent.cloned().unwrap_or_default();
        let favorites = self.read_favorites();
        let view = cx.new(|cx| CommandPalette::new(repo, recent, favorites, window, cx));
        let events = cx.subscribe_in(&view, window, Self::on_palette_event);
        self.palette = Some(OpenPalette {
            view,
            focus,
            _events: events,
        });
        cx.notify();
    }

    /// Whether a question on screen waits for its answer first.
    pub(super) fn has_question(&self, cx: &App) -> bool {
        let repo = self.active_repo();
        repo.is_some_and(|repo| repo.read(cx).prompt().is_some())
            || self.shown_tab().is_some_and(|tab| self.is_asking(tab, cx))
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
        self.answer_first(window, cx);
        cx.notify();
    }

    /// Keeps a choice for the next empty field, which lists the toolbar already.
    fn remember_command(&mut self, repo: &RepoView, id: &CommandId) {
        let returns = match id {
            CommandId::App(_) => true,
            CommandId::Repo(id) => id.can_come_back(),
            CommandId::Favorite(_) => false,
        };
        if !returns || repo.toolbar_commands().iter().any(|c| c.id == *id) {
            return;
        }
        let path = repo.path().to_owned();
        let recent = self.recent_commands.entry(path).or_default();
        recent.retain(|old| !is_same(old, id));
        recent.insert(0, id.clone());
        recent.truncate(RECENT);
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
        let PaletteEvent::Chosen { choice, recent } = event else {
            return;
        };
        let repo = self.active_repo().cloned();
        if let (Some(repo), Some(id)) = (&repo, recent) {
            self.remember_command(repo.read(cx), id);
        }
        match (choice, repo) {
            (Choice::Run(CommandId::App(command)), _) => {
                window.dispatch_action(command.action(), cx);
            }
            (Choice::Run(CommandId::Repo(command)), Some(repo)) => {
                repo.update(cx, |repo, cx| repo.run_command(command, window, cx));
            }
            (Choice::Run(CommandId::Favorite(command)), _) => {
                self.run_favorite(command, window, cx);
            }
            (Choice::Search(text), Some(repo)) => {
                repo.update(cx, |repo, cx| repo.search_for(text, window, cx));
            }
            _ => {}
        }
    }
}
