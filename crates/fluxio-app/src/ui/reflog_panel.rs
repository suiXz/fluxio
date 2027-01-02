//! The reflog of HEAD or of a branch, listed in the side panel.

use std::collections::HashSet;
use std::rc::Rc;

use fluxio_core::{CommitDetails, CommitId, DiffSource, ReflogAction, ReflogEntry, ReflogRow};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, Sizable, StyledExt, VirtualListScrollHandle, button::Button, v_virtual_list,
};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, SharedString, Subscription, TestSupportExt, Window,
    div, prelude::*, px, size,
};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::detail_panel::{FileRow, change_row};
use super::marks::Mark;
use super::reflog_actions::entry_menu;
use super::repo_view::RepoView;
use super::signs::{Sign, sign_button};
use super::theme::{muted_on, selection, skin};
use super::{PANEL_PADDING, scrolling, zoomed};
use crate::i18n::edit_menu;
use crate::model::format::{clock, full_date, now_seconds};
use crate::model::reflog_list::{
    ReflogFilter, ReflogLine, action_label, entry_text, group_text, reflog_lines,
};

const DAY_ROW: f32 = 26.0;
const ENTRY_ROW: f32 = 42.0;

/// The reflog shown in the side panel.
pub struct ReflogPanel {
    /// `HEAD` or a branch name.
    name: String,
    /// References that have a reflog, for the menu of the header.
    names: Vec<String>,
    /// `None` while loading; empty when git keeps no reflog for it.
    entries: Option<Vec<ReflogEntry>>,
    /// Commits of the entries that no ref reaches.
    lost: HashSet<CommitId>,
    /// Folded runs opened, by the index of their newest entry.
    expanded: HashSet<usize>,
    only_lost: bool,
    search: Entity<InputState>,
    /// Entry chosen in the list.
    current: Option<usize>,
    /// The chosen commit when it is off the graph; `None` inside while loading, `Err` once git
    /// removed it.
    off_graph: Option<(CommitId, Option<Result<CommitDetails, ()>>)>,
    _search_changes: Subscription,
}

impl ReflogPanel {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn entries(&self) -> Option<&[ReflogEntry]> {
        self.entries.as_deref()
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn is_lost(&self, id: &CommitId) -> bool {
        self.lost.contains(id)
    }

    fn filter(&self, cx: &gpui_kit::App) -> ReflogFilter {
        ReflogFilter {
            only_lost: self.only_lost,
            query: self.search.read(cx).value().to_string(),
        }
    }

    /// The lines on screen.
    /// Whether git has removed the commit shown off the graph.
    pub fn is_gone(&self, id: &CommitId) -> bool {
        matches!(&self.off_graph, Some((shown, Some(Err(())))) if shown == id)
    }

    pub fn lines(&self, cx: &gpui_kit::App) -> Vec<ReflogLine> {
        let Some(entries) = &self.entries else {
            return Vec::new();
        };
        let filter = self.filter(cx);
        reflog_lines(entries, &self.expanded, &filter, &self.lost, now_seconds())
    }
}

impl RepoView {
    /// ⌘Y: opens HEAD's reflog, or closes the panel.
    pub(super) fn on_show_reflog(
        &mut self,
        _: &super::actions::ShowReflog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.reflog.is_some() {
            true => self.close_reflog(cx),
            false => self.open_reflog("HEAD", window, cx),
        }
    }

    pub fn reflog(&self) -> Option<&ReflogPanel> {
        self.reflog.as_ref()
    }

    /// Lists the moves of `name` (`HEAD` or a branch) in the side panel.
    pub fn open_reflog(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison.take().is_some() {
            self.close_diff(cx);
        }
        self.history = None;
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("reflog.search")));
        let changes = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.reflog_scroll = VirtualListScrollHandle::new();
        self.reflog = Some(ReflogPanel {
            name: name.to_owned(),
            names: Vec::new(),
            entries: None,
            lost: HashSet::new(),
            expanded: HashSet::new(),
            only_lost: false,
            search,
            current: None,
            off_graph: None,
            _search_changes: changes,
        });
        self.load_reflog(cx);
    }

    pub fn close_reflog(&mut self, cx: &mut Context<Self>) {
        self.reflog = None;
        cx.notify();
    }

    /// Reads the reflog again in the background; the list on screen stays until then.
    pub(super) fn load_reflog(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.reflog else {
            return;
        };
        let name = panel.name.clone();
        let reader = self.reader.clone();
        let task = cx.background_spawn(async move {
            let entries = reader.reflog(&name).map(Option::unwrap_or_default);
            let names = reader.reflog_names().unwrap_or_default();
            (entries, names)
        });
        self._reflog_load = Some(cx.spawn(async move |this, cx| {
            let (entries, names) = task.await;
            let _ = this.update(cx, |view, cx| {
                let lost = entries.as_ref().map(|e| view.lost_commits(e)).ok();
                if let Some(panel) = &mut view.reflog {
                    panel.names = names;
                    panel.entries = Some(entries.unwrap_or_default());
                    panel.lost = lost.unwrap_or_default();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Commits of the entries that the graph does not hold, whatever is hidden from it.
    fn lost_commits(&self, entries: &[ReflogEntry]) -> HashSet<CommitId> {
        let Some(snapshot) = self.snapshot() else {
            return HashSet::new();
        };
        if snapshot.is_partial() {
            return HashSet::new();
        }
        entries
            .iter()
            .map(|entry| &entry.new)
            .filter(|id| !snapshot.knows(id))
            .cloned()
            .collect()
    }

    /// Reads another reference's reflog in the same panel.
    pub fn show_reflog_of(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.reflog else {
            return;
        };
        panel.name = name.to_owned();
        panel.entries = None;
        panel.expanded.clear();
        panel.current = None;
        panel.off_graph = None;
        self.reflog_scroll = VirtualListScrollHandle::new();
        self.load_reflog(cx);
    }

    pub fn toggle_only_lost(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.reflog {
            panel.only_lost = !panel.only_lost;
        }
        cx.notify();
    }

    pub fn toggle_reflog_group(&mut self, first: usize, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.reflog
            && !panel.expanded.remove(&first)
        {
            panel.expanded.insert(first);
        }
        cx.notify();
    }

    /// Selects the entry's commit in the graph, or shows it under the list when the graph does
    /// not hold it.
    pub fn open_reflog_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.reflog else {
            return;
        };
        let Some(entry) = panel.entries.as_ref().and_then(|e| e.get(index)) else {
            return;
        };
        let id = entry.new.clone();
        panel.current = Some(index);
        panel.off_graph = None;
        let row = self.snapshot().and_then(|snapshot| snapshot.row_of(&id));
        match row {
            Some(row) => {
                let changed = self.selected != Some(row);
                self.selected = Some(row);
                self.selection.clear();
                self.working.deselect();
                self.scroll_to_row(row);
                if changed {
                    self.close_diff(cx);
                    self.load_detail(cx);
                }
            }
            None => self.load_off_graph(id, cx),
        }
        cx.notify();
    }

    fn load_off_graph(&mut self, id: CommitId, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.reflog {
            panel.off_graph = Some((id.clone(), None));
        }
        let reader = self.reader.clone();
        let wanted = id.clone();
        let task = cx.background_spawn(async move { reader.commit_details(&wanted) });
        self._reflog_commit_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|_| ());
            let _ = this.update(cx, |view, cx| {
                if let Some(panel) = &mut view.reflog
                    && let Some((shown, details)) = &mut panel.off_graph
                    && *shown == id
                {
                    *details = Some(result);
                }
                cx.notify();
            });
        }));
    }

    /// The commit shown under the list, with its files, once read.
    pub fn reflog_commit(&self) -> Option<&CommitDetails> {
        let (_, details) = self.reflog.as_ref()?.off_graph.as_ref()?;
        details.as_ref()?.as_ref().ok()
    }

    fn open_reflog_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(details) = self.reflog_commit() else {
            return;
        };
        let id = details.commit.id.clone();
        self.show_diff(path, DiffSource::Commit(id), window, cx);
    }
}

/// Header, search, the list, then the commit off the graph if one is chosen.
pub fn render(
    view: &RepoView,
    panel_state: &ReflogPanel,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let names = panel_state.names.clone();
    let entity = cx.entity().downgrade();
    let chooser = Button::new("reflog-name")
        .label(panel_state.name.clone())
        .outline()
        .xsmall()
        .dropdown_menu(move |mut menu, _, _| {
            for name in &names {
                let (entity, name) = (entity.clone(), name.clone());
                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                    let _ = entity.update(cx, |view, cx| view.show_reflog_of(&name, cx));
                }));
            }
            menu
        });
    let header = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().font_semibold().child(t!("reflog.title")))
        .child(chooser)
        .child(div().flex_1())
        .child(
            sign_button("reflog-close", Sign::Close, t!("reflog.close"), cx)
                .on_click(cx.listener(|view, _, _, cx| view.close_reflog(cx))),
        );
    let only_lost = panel_state.only_lost;
    let toggle = div()
        .id("reflog-only-lost")
        .test_support()
        .aria_label(t!("reflog.only_lost"))
        .flex()
        .gap_2()
        .items_center()
        .text_xs()
        .cursor_pointer()
        .on_click(cx.listener(|view, _, _, cx| view.toggle_only_lost(cx)))
        .child(Mark::tick(only_lost))
        .child(t!("reflog.only_lost"));
    let panel = panel
        .child(header)
        .child(
            Input::new(&panel_state.search)
                .id("reflog-search")
                .small()
                .context_menu(edit_menu),
        )
        .child(toggle);
    let Some(entries) = &panel_state.entries else {
        return panel
            .child(div().text_color(muted).child("…"))
            .into_any_element();
    };
    if entries.is_empty() {
        let text = match panel_state.name == "HEAD" && panel_state.names.is_empty() {
            true => t!("reflog.disabled"),
            false => t!("reflog.empty", name = panel_state.name),
        };
        return panel
            .child(
                div()
                    .id("reflog-empty")
                    .test_support()
                    .aria_label(text.clone())
                    .text_color(muted)
                    .child(text),
            )
            .into_any_element();
    }
    let lines = Rc::new(panel_state.lines(cx));
    if lines.is_empty() {
        let text = t!("reflog.no_match");
        return panel
            .child(
                div()
                    .id("reflog-empty")
                    .test_support()
                    .aria_label(text.clone())
                    .text_color(muted)
                    .child(text),
            )
            .into_any_element();
    }
    let zoom = view.zoom();
    let sizes = Rc::new(
        lines
            .iter()
            .map(|line| {
                let height = match line {
                    ReflogLine::Day(_) => DAY_ROW,
                    _ => ENTRY_ROW,
                };
                size(px(1.), px(height * zoom))
            })
            .collect::<Vec<_>>(),
    );
    let shown = lines.clone();
    let list = v_virtual_list(
        cx.entity(),
        "reflog-entries",
        sizes,
        move |view, range, _, cx| range.map(|i| line(view, &shown[i], i, cx)).collect(),
    );
    let footer = t!("reflog.footer");
    let panel = panel
        .child(scrolling(
            "reflog-scroll",
            list,
            &view.reflog_scroll,
            px(PANEL_PADDING * zoom),
        ))
        .child(
            div()
                .id("reflog-footer")
                .test_support()
                .aria_label(footer.clone())
                .text_xs()
                .text_color(muted)
                .child(footer),
        );
    match &panel_state.off_graph {
        Some((id, details)) => panel
            .child(off_graph(view, id, details.as_ref(), cx))
            .into_any_element(),
        None => panel.into_any_element(),
    }
}

fn line(view: &RepoView, line: &ReflogLine, i: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(panel) = view.reflog() else {
        return div().into_any_element();
    };
    let Some(entries) = panel.entries() else {
        return div().into_any_element();
    };
    let (muted, head) = (cx.theme().muted_foreground, view.head_name());
    match line {
        ReflogLine::Day(text) => div()
            .id(("reflog-day", i))
            .test_support()
            .aria_label(text.clone())
            .h(zoomed(DAY_ROW))
            .flex()
            .items_end()
            .pb_1()
            .text_xs()
            .text_color(muted)
            .child(text.clone())
            .into_any_element(),
        ReflogLine::Entry(index) | ReflogLine::Inner(index) => {
            let inner = matches!(line, ReflogLine::Inner(_));
            entry_row(panel, &entries[*index], *index, inner, &head, cx)
        }
        ReflogLine::Group { row, expanded } => {
            group_row(panel, entries, *row, *expanded, &head, cx)
        }
    }
}

fn entry_row(
    panel: &ReflogPanel,
    entry: &ReflogEntry,
    index: usize,
    inner: bool,
    head: &str,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let (active, hover, warning) = (selection(cx), theme.list_hover, theme.warning);
    let action = action_label(&entry.action);
    let text = entry_text(entry);
    let label = [action, text.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let origin = format!(
        "{} · {} · {}",
        entry.selector,
        entry.new.short(),
        clock(entry.time)
    );
    let tip = format!("{}\n{}", entry.message, full_date(entry.time));
    let current = panel.current == Some(index);
    let muted = muted_on(current, cx);
    let lost = panel.is_lost(&entry.new);
    let weak = cx.entity().downgrade();
    let (selector, id, at) = (entry.selector.clone(), entry.new.clone(), entry.new.clone());
    let tag = |text: SharedString, color| {
        div()
            .flex_none()
            .px_1()
            .rounded(zoomed(skin(cx).row_radius))
            .text_xs()
            .text_color(color)
            .border_1()
            .border_color(color)
            .child(text)
    };
    div()
        .id(("reflog-entry", index))
        .test_support()
        .aria_label(label)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .h(zoomed(ENTRY_ROW))
        .w_full()
        .px_1()
        .when(inner, |row| row.pl(zoomed(16.)))
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .when(current, |row| row.bg(active))
        .when(!current, |row| row.hover(move |d| d.bg(hover)))
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            view.open_reflog_entry(index, cx);
            if event.click_count() == 2 {
                view.ask_checkout_entry(at.clone(), window, cx);
            }
        }))
        .flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .flex()
                        .gap_1()
                        .when(!action.is_empty(), |d| {
                            d.child(div().flex_none().font_semibold().child(action))
                        })
                        .child(div().truncate().child(text)),
                )
                .child(div().truncate().text_xs().text_color(muted).child(origin)),
        )
        .children(
            (!inner)
                .then(|| back_button(entry, index, head, cx))
                .flatten(),
        )
        .when(lost, |row| {
            row.child(
                tag(t!("reflog.lost").into_owned().into(), warning)
                    .id(("reflog-lost", index))
                    .test_support()
                    .aria_label(t!("reflog.lost")),
            )
        })
        .when(index == 0 && !lost, |row| {
            row.child(tag(t!("reflog.current").into_owned().into(), muted))
        })
        .context_menu(move |menu, _, cx| entry_menu(menu, &weak, selector.clone(), id.clone(), cx))
        .into_any_element()
}

fn group_row(
    panel: &ReflogPanel,
    entries: &[ReflogEntry],
    row: ReflogRow,
    expanded: bool,
    head: &str,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let ReflogRow::Group { first, last, .. } = row else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let (hover, active) = (theme.list_hover, selection(cx));
    let action = action_label(&entries[first].action);
    let text = group_text(entries, row);
    let chevron = Sign::fold(expanded);
    let origin = format!(
        "{} – {} · {}",
        entries[first].selector,
        entries[last].selector,
        clock(entries[first].time)
    );
    let current = panel.current == Some(first);
    let muted = muted_on(current, cx);
    let weak = cx.entity().downgrade();
    let (selector, id) = (entries[first].selector.clone(), entries[first].new.clone());
    div()
        .id(("reflog-group", first))
        .test_support()
        .aria_label(format!("{action} {text}"))
        .h(zoomed(ENTRY_ROW))
        .w_full()
        .px_1()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .when(current, |row| row.bg(active))
        .when(!current, |row| row.hover(move |d| d.bg(hover)))
        .on_click(cx.listener(move |view, _, _, cx| view.open_reflog_entry(first, cx)))
        .flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .id(("reflog-chevron", first))
                .test_support()
                .flex_none()
                .px_1()
                .on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    view.toggle_reflog_group(first, cx)
                }))
                .child(chevron),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(div().flex_none().font_semibold().child(action))
                        .child(div().truncate().child(text)),
                )
                .child(div().truncate().text_xs().text_color(muted).child(origin)),
        )
        .children(back_button(&entries[first], first, head, cx))
        .context_menu(move |menu, _, cx| entry_menu(menu, &weak, selector.clone(), id.clone(), cx))
        .into_any_element()
}

/// On the end of a rebase of the current branch: goes back before it.
fn back_button(
    entry: &ReflogEntry,
    index: usize,
    head: &str,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let ReflogAction::Rebase { step, .. } = &entry.action else {
        return None;
    };
    let branch = entry.message.split_once("refs/heads/")?.1;
    let branch = branch.split(" onto ").next();
    if step != "finish" || branch != Some(head) {
        return None;
    }
    let ended = entry.new.clone();
    Some(button(
        ("reflog-before", index),
        t!("before_rebase.button"),
        Look::Plain,
        cx,
        move |view, window, cx| {
            cx.stop_propagation();
            view.ask_before_rebase(Some(ended.clone()), window, cx)
        },
    ))
}

/// The chosen commit that no ref holds: a warning, its title and its files.
fn off_graph(
    view: &RepoView,
    id: &CommitId,
    details: Option<&Result<CommitDetails, ()>>,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, warning, border) = (theme.muted_foreground, theme.warning, theme.border);
    let pane = div()
        .id("reflog-commit")
        .test_support()
        .flex_none()
        .max_h(zoomed(280.))
        .overflow_y_scroll()
        .border_t_1()
        .border_color(border)
        .pt_2()
        .flex()
        .flex_col()
        .gap_1();
    let details = match details {
        None => {
            return pane
                .child(div().text_color(muted).child("…"))
                .into_any_element();
        }
        Some(Err(())) => {
            let text = t!("reflog.gone", sha = id.short());
            return pane
                .child(
                    div()
                        .id("reflog-gone")
                        .test_support()
                        .aria_label(text.clone())
                        .italic()
                        .text_color(muted)
                        .child(text),
                )
                .into_any_element();
        }
        Some(Ok(details)) => details,
    };
    let banner = t!("reflog.lost_banner");
    let commit = &details.commit;
    let origin = format!(
        "{} · {} · {}",
        commit.id.short(),
        commit.author.name,
        full_date(commit.author.time)
    );
    let mut pane = pane
        .child(
            div()
                .id("reflog-banner")
                .test_support()
                .aria_label(banner.clone())
                .p_2()
                .rounded(zoomed(skin(cx).row_radius))
                .text_xs()
                .text_color(warning)
                .border_1()
                .border_color(warning)
                .child(banner),
        )
        .child(
            div()
                .id("reflog-commit-summary")
                .test_support()
                .aria_label(commit.summary.clone())
                .font_semibold()
                .child(commit.summary.clone()),
        )
        .child(div().text_xs().text_color(muted).child(origin))
        .child(
            div()
                .flex()
                .gap_2()
                .py_1()
                .child({
                    let at = commit.id.clone();
                    Button::new("reflog-create-branch")
                        .small()
                        .label(t!("branch.create.menu"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.ask_new_branch(at.clone(), window, cx)
                        }))
                })
                .child({
                    let at = commit.id.clone();
                    Button::new("reflog-checkout")
                        .small()
                        .label(t!("refs_menu.switch"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.ask_checkout_entry(at.clone(), window, cx)
                        }))
                }),
        );
    for (i, change) in details.changes.iter().enumerate() {
        let path = change.path.clone();
        let row = FileRow {
            id: ("reflog-file", i).into(),
            has_history: false,
            button: None,
            area: None,
            chosen: false,
            versions: view.versions_in(commit, change),
            depth: None,
        };
        pane = pane.child(change_row(
            view,
            row,
            change,
            cx,
            move |view, _, window, cx| view.open_reflog_file(path.clone(), window, cx),
        ));
    }
    pane.into_any_element()
}
