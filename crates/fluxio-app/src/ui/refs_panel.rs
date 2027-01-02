use std::collections::HashSet;
use std::rc::Rc;

use fluxio_core::{
    GitRef, RefKind, Remote, Submodule, SubmoduleState, Worktree, safe_to_copy, without_secrets,
};
use fluxio_git::actions::GitAction;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, FontWeight, Hsla, SharedString,
    TestSupportExt, WeakEntity, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::branch_drop::{self, DragState, LabelColors};
use super::branch_hover;
use super::branch_picks;
use super::commands::{RepoCommand, item_of};
use super::icons;
use super::notifications::home_path;
use super::patch_export::stash_export;
use super::ref_commands::ref_menu;
use super::remote_actions::change_entries;
use super::repo_view::RepoView;
use super::shell;
use super::signs::Sign;
use super::theme::{lane_hsla, selection, skin};
use super::{forge, gitflow_rows, roomy, scrolling, toolbar, zoomed};
use crate::i18n::edit_menu;
use crate::model::format::{remote_summary, tag_summary};
use crate::model::ref_tree::{
    FolderRow, PanelRow, PullNote, SectionKind, remote_of_folder, section_label,
    section_title as section_name, worktree_label,
};
use crate::open_with::{reveal, reveal_entry};

const INDENT: f32 = 24.0;
/// Space on both sides of the rows.
const ROW_INSET: f32 = 10.0;
/// Space before the title of a section.
pub(super) const TITLE_INSET: f32 = ROW_INSET + 4.0;
/// Space above the line between two sections, then under it.
const ABOVE_LINE: f32 = 8.0;
const UNDER_LINE: f32 = 5.0;

pub fn render(view: &mut RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let rows = view.refs_rows(cx);
    let (row_height, zoom) = (skin(cx).ref_row, view.zoom());
    let height = |(i, row): (usize, &PanelRow)| match has_line(i, row) {
        true => row_height + ABOVE_LINE + UNDER_LINE,
        false => row_height,
    };
    let heights = rows.iter().enumerate().map(height);
    let sizes = Rc::new(heights.map(|h| size(px(1.), px(h * zoom))).collect());
    let list = v_virtual_list(
        cx.entity(),
        "refs-rows",
        sizes,
        move |view, range, _, cx| {
            let rows = view.cached_refs_rows();
            view.ask_shown_checks(&rows, range.clone(), cx);
            let hidden: HashSet<String> = view
                .snapshot()
                .map(|s| s.hidden_names().clone())
                .unwrap_or_default();
            let counts = |row: &PanelRow| remote_counts(view, row);
            let tip = |row: &PanelRow| tag_tip(view, row).or_else(|| busy_tip(view, row));
            let marks = |row: &PanelRow, cx: &Context<RepoView>| match row {
                PanelRow::Leaf { git_ref, .. } => Marks {
                    drag: view.drag_state(git_ref, cx),
                    is_picked: view.is_picked(git_ref),
                    has_merged: false,
                },
                PanelRow::Section {
                    kind: SectionKind::Local,
                    ..
                } => Marks {
                    has_merged: view.has_merged_branches(),
                    ..Marks::default()
                },
                _ => Marks::default(),
            };
            let remotes = view.snapshot().map(|s| s.remotes.clone());
            let remotes = remotes.unwrap_or_default();
            range
                .map(|i| {
                    let (row, lane) = (&rows[i], lane_color(view, &rows[i], cx));
                    let pull = match row {
                        PanelRow::Pull(number) => forge::pull_row(view, *number, cx),
                        PanelRow::PullNote(note) => Some(forge::note_row(view, *note, cx)),
                        _ => None,
                    };
                    let shown = match remote_of(&remotes, row) {
                        Some(remote) => remote_row(remote, row, cx),
                        None if pull.is_some() => div().children(pull).into_any_element(),
                        None => render_row(
                            row,
                            lane,
                            counts(row),
                            tip(row),
                            &hidden,
                            marks(row, cx),
                            cx,
                        ),
                    };
                    match row {
                        PanelRow::Section { .. } | PanelRow::PullNote(_) => {
                            under_line(shown, has_line(i, row), cx)
                        }
                        _ => div()
                            .w_full()
                            .px(zoomed(ROW_INSET))
                            .child(shown)
                            .into_any_element(),
                    }
                })
                .collect()
        },
    );

    let (field, muted) = (cx.theme().muted, shell::quiet_text(cx));
    div()
        .id("refs-panel")
        .test_support()
        .on_scroll(cx.listener(|view, _, _, cx| view.stop_hover(cx)))
        .size_full()
        .when(skin(cx).vivid.is_some(), |panel| {
            panel.pt(zoomed(skin(cx).panel_gap))
        })
        .flex()
        .flex_col()
        .child(
            div().px(zoomed(ROW_INSET)).pb_2().child(
                Input::new(&view.refs_filter)
                    .id("refs-filter")
                    .prefix(Icon::new(icons::SEARCH).small().text_color(muted))
                    .bordered(false)
                    .rounded(zoomed(skin(cx).button_radius))
                    .bg(field)
                    .context_menu(edit_menu),
            ),
        )
        .child(scrolling("refs-scroll", list, &view.refs_scroll, px(0.)))
        .into_any_element()
}

/// Color of a branch in the graph, for the label that follows the pointer in a drag.
fn lane_color(view: &RepoView, row: &PanelRow, cx: &App) -> Hsla {
    let lane = match (view.snapshot(), row) {
        (Some(snapshot), PanelRow::Leaf { git_ref, .. }) => snapshot
            .row_of(&git_ref.target)
            .map(|row| snapshot.graph.lane(row)),
        _ => None,
    };
    lane.map_or_else(|| shell::quiet_text(cx), |lane| lane_hsla(lane, cx))
}

fn row_icon(icon: IconName, tint: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .child(Icon::new(icon).small().text_color(tint))
}

/// The color of a section, the same for all its icons.
fn section_color(kind: SectionKind, cx: &App) -> Hsla {
    lane_hsla(kind.lane(), cx)
}

/// Whether a line sets a row apart from the section above it.
fn has_line(index: usize, row: &PanelRow) -> bool {
    let is_apart = matches!(
        row,
        PanelRow::Section { .. } | PanelRow::PullNote(PullNote::SignIn)
    );
    index > 0 && is_apart
}

fn under_line(section: AnyElement, has_line: bool, cx: &App) -> AnyElement {
    let line = div()
        .mx(zoomed(ROW_INSET))
        .mt(zoomed(ABOVE_LINE))
        .h(zoomed(UNDER_LINE))
        .border_t_1()
        .border_color(cx.theme().border);
    div()
        .w_full()
        .when(has_line, |place| place.child(line))
        .child(section)
        .into_any_element()
}

/// The name of a section after its arrow, in the text of the rows but stronger.
pub(super) fn section_title(label: String, collapsed: bool, cx: &App) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(zoomed(6.))
        .text_size(zoomed(skin(cx).text))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(quiet_sign(Sign::fold(!collapsed), cx))
        .child(label)
}

fn quiet_sign(sign: Sign, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .text_color(shell::quiet_text(cx))
        .child(sign)
}

/// The remote a row stands for.
fn remote_of<'a>(remotes: &'a [Remote], row: &PanelRow) -> Option<&'a Remote> {
    match row {
        PanelRow::Folder(folder) => remote_of_folder(remotes, &folder.key),
        PanelRow::Remote(name) => remotes.iter().find(|r| r.name == *name),
        _ => None,
    }
}

/// How far a local branch is from the remote one it follows.
fn remote_counts(view: &RepoView, row: &PanelRow) -> Option<String> {
    let PanelRow::Leaf { git_ref, .. } = row else {
        return None;
    };
    let local = git_ref.kind == RefKind::LocalBranch;
    let state = view.snapshot()?.branch_state(&git_ref.name)?;
    let counts = (local && state.on_remote).then(|| toolbar::counts(state));
    counts.filter(|counts| !counts.is_empty())
}

/// The other worktree a local branch is checked out in, said when the pointer rests on it.
fn busy_tip(view: &RepoView, row: &PanelRow) -> Option<String> {
    let PanelRow::Leaf { git_ref, .. } = row else {
        return None;
    };
    let local = git_ref.kind == RefKind::LocalBranch;
    let path = view.busy_worktree(git_ref).filter(|_| local)?;
    Some(t!("worktree.used_by", path = home_path(&path)).into_owned())
}

/// What a tag is, shown when the pointer rests on it.
fn tag_tip(view: &RepoView, row: &PanelRow) -> Option<String> {
    let PanelRow::Leaf { git_ref, .. } = row else {
        return None;
    };
    let is_tag = git_ref.kind == RefKind::Tag;
    let tag = view.snapshot()?.tag(&git_ref.name).filter(|_| is_tag)?;
    Some(tag_summary(tag))
}

/// Chooses at once every branch already merged.
fn merged_button(cx: &mut Context<RepoView>) -> impl IntoElement {
    let theme = cx.theme();
    let hover = theme.list_hover;
    let label: SharedString = t!("branches.pick_merged").into();
    div()
        .id("pick-merged")
        .test_support()
        .aria_label(label.clone())
        .min_w_0()
        .truncate()
        .px_2()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .text_color(theme.foreground)
        .cursor_pointer()
        .hover(move |button| button.bg(hover))
        .on_click(cx.listener(|view, _, _, cx| {
            cx.stop_propagation();
            view.pick_merged(cx);
        }))
        // A long count can cut it.
        .tooltip({
            let label = label.clone();
            move |window, cx| Tooltip::new(label.clone()).build(window, cx)
        })
        .child(label)
}

/// How a row stands out in the panel.
#[derive(Clone, Copy, Default)]
struct Marks {
    /// What the drag of a branch makes of it.
    drag: DragState,
    is_picked: bool,
    /// Branches can be chosen from the title of the section.
    has_merged: bool,
}

fn several(view: &WeakEntity<RepoView>, cx: &App) -> bool {
    let view = view.upgrade();
    view.is_some_and(|view| view.read(cx).has_several_branches())
}

fn render_row(
    row: &PanelRow,
    lane: Hsla,
    counts: Option<String>,
    tip: Option<String>,
    hidden: &HashSet<String>,
    marks: Marks,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let muted = shell::quiet_text(cx);
    let Marks {
        drag,
        is_picked,
        has_merged,
    } = marks;
    match row {
        PanelRow::Section {
            kind: SectionKind::Flow,
            collapsed,
            ..
        } => gitflow_rows::header(*collapsed, cx),
        PanelRow::FlowGroup(kind, is_empty) => gitflow_rows::group(*kind, *is_empty, cx),
        PanelRow::Section {
            kind,
            count,
            collapsed,
        } => {
            let label = section_label(*kind);
            let kind = *kind;
            let row = div()
                .id(ElementId::Name(
                    format!("section:{}", section_name(kind)).into(),
                ))
                .test_support()
                .aria_label(format!("{label} {count}"))
                .h(zoomed(skin(cx).ref_row))
                .w_full()
                .pl(zoomed(TITLE_INSET))
                .pr(zoomed(ROW_INSET + 10.))
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_section(kind, cx)))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("section-title:{}", section_name(kind)).into(),
                        ))
                        .test_support()
                        .flex_none()
                        .child(section_title(label, *collapsed, cx)),
                )
                .child(div().flex_1())
                .when(has_merged, |row| row.child(merged_button(cx)))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("section-count:{}", section_name(kind)).into(),
                        ))
                        .test_support()
                        .flex_none()
                        .child(count.to_string()),
                );
            match kind {
                SectionKind::Pulls { .. } => {
                    let entity = cx.entity().downgrade();
                    row.context_menu(move |menu, _, cx| forge::section_menu(menu, &entity, cx))
                        .into_any_element()
                }
                SectionKind::Remote => {
                    let entity = cx.entity().downgrade();
                    row.context_menu(move |menu, _, cx| remotes_section_entries(menu, &entity, cx))
                        .into_any_element()
                }
                SectionKind::Tags => {
                    let entity = cx.entity().downgrade();
                    row.context_menu(move |menu, _, cx| tags_section_entries(menu, &entity, cx))
                        .into_any_element()
                }
                SectionKind::Worktrees => {
                    let entity = cx.entity().downgrade();
                    row.context_menu(move |menu, _, cx| {
                        worktrees_section_entries(menu, &entity, cx)
                    })
                    .into_any_element()
                }
                SectionKind::Submodules => {
                    let entity = cx.entity().downgrade();
                    row.context_menu(move |menu, _, cx| {
                        submodules_section_entries(menu, &entity, cx)
                    })
                    .into_any_element()
                }
                _ => row.into_any_element(),
            }
        }
        PanelRow::Folder(folder) => folder_line(folder, cx).test_support().into_any_element(),
        PanelRow::Leaf {
            git_ref,
            name,
            depth,
            is_head,
        } => {
            let target = git_ref.clone();
            let menu_ref = git_ref.clone();
            let is_hidden = hidden.contains(&git_ref.name);
            let busy = git_ref.kind == RefKind::LocalBranch && tip.is_some();
            let entity = cx.entity().downgrade();
            let icon = match git_ref.kind {
                RefKind::Tag => icons::TAG,
                RefKind::Stash => icons::STASH,
                _ if *is_head => icons::CURRENT,
                _ => icons::BRANCH,
            };
            let header = shell::header(cx);
            let current = header.fill.unwrap_or(cx.theme().accent);
            // On a strong color, everything in the row takes its ink.
            let vivid = header.fill.filter(|_| *is_head).map(|_| header.ink);
            let colors = LabelColors::of_lane(lane, *is_head, cx);
            let section = match git_ref.kind {
                RefKind::Tag => SectionKind::Tags,
                RefKind::Stash => SectionKind::Stashes,
                RefKind::RemoteBranch { .. } => SectionKind::Remote,
                _ => SectionKind::Local,
            };
            let tint = vivid.unwrap_or_else(|| section_color(section, cx));
            let quiet = vivid.unwrap_or(muted);
            line(
                ElementId::Name(format!("ref:{}", git_ref.name).into()),
                *depth,
                cx,
            )
            .test_support()
            .aria_label(match git_ref.kind {
                RefKind::Stash => name.clone(),
                _ => git_ref.name.clone(),
            })
            .when(*is_head, |row| {
                row.bg(current).font_weight(FontWeight::SEMIBOLD)
            })
            .when(is_picked, |row| row.bg(selection(cx)))
            .when_some(vivid, |row, ink| row.text_color(ink))
            .when(is_hidden, |row| row.text_color(muted).line_through())
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if view.pick_branch(&target, event.modifiers(), cx) {
                    return;
                }
                if event.click_count() == 2 {
                    view.open_branch(&target, window, cx);
                } else {
                    view.reveal_ref(&target, window, cx);
                }
            }))
            .when_some(tip, |row, tip| {
                row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .map(|row| {
                let view = cx.entity().downgrade();
                let row = branch_hover::hoverable(row, git_ref, view.clone());
                branch_drop::draggable(row, git_ref, colors, drag, view, cx)
            })
            .child(row_icon(icon, tint))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(busy, |row| {
                row.child(
                    div()
                        .id(ElementId::Name(format!("busy:{}", git_ref.name).into()))
                        .test_support()
                        .flex_none()
                        .child(Icon::new(icons::WORKTREE).xsmall().text_color(muted)),
                )
            })
            .children(counts.map(|counts| {
                div()
                    .id(ElementId::Name(format!("counts:{}", git_ref.name).into()))
                    .test_support()
                    .aria_label(counts.clone())
                    .flex_none()
                    .text_xs()
                    .text_color(quiet)
                    .child(counts)
            }))
            .children(
                // Named without its prefix: it is in the section of GitFlow.
                (*depth == 1 && git_ref.kind == RefKind::LocalBranch && *name != git_ref.name)
                    .then(|| gitflow_rows::finish_button(git_ref, cx)),
            )
            .context_menu(move |menu, window, cx| {
                let menu = roomy(menu, window);
                if is_picked && several(&entity, cx) {
                    return branch_picks::menu(menu, &entity, cx);
                }
                let menu = match menu_ref.kind {
                    RefKind::Stash => stash_entries(menu, &menu_ref, &entity).separator(),
                    _ => menu,
                };
                ref_menu(menu, &menu_ref, &entity, cx)
            })
            .into_any_element()
        }
        PanelRow::Worktree { worktree, current } => worktree_row(worktree, *current, cx),
        PanelRow::Submodule(sub) => submodule_row(sub, cx),
        // Drawn apart; gone from the list a moment ago.
        PanelRow::Pull(_) | PanelRow::PullNote(_) => div().into_any_element(),
        // The settings no longer name it.
        PanelRow::Remote(name) => line("remote-gone".into(), 1, cx)
            .child(name.clone())
            .into_any_element(),
    }
}

/// A folder: quieter than what it holds, unless it stands for a remote.
fn folder_line(
    folder: &FolderRow,
    cx: &mut Context<RepoView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let FolderRow {
        section,
        key,
        name,
        depth,
        expanded,
        count,
    } = folder;
    let is_remote = folder.is_remote();
    let toggled = key.clone();
    let quiet = shell::quiet_text(cx);
    let icon = match (is_remote, expanded) {
        (true, _) => icons::REMOTE,
        (false, true) => icons::FOLDER_OPEN,
        (false, false) => icons::FOLDER,
    };
    line(ElementId::Name(format!("folder:{key}").into()), *depth, cx)
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_folder(&toggled, cx)))
        .child(row_icon(icon, section_color(*section, cx)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(!is_remote, |label| {
                    label.font_weight(FontWeight::MEDIUM).text_color(quiet)
                })
                .child(name.clone()),
        )
        .child(quiet_sign(Sign::fold(*expanded), cx))
        .when(!expanded, |row| {
            row.child(
                div()
                    .id(ElementId::Name(format!("count:{key}").into()))
                    .test_support()
                    .aria_label(count.to_string())
                    .flex_1()
                    .text_right()
                    .text_xs()
                    .text_color(quiet)
                    .child(count.to_string()),
            )
        })
}

/// A remote: the folder of its branches, or its name alone before the first fetch.
fn remote_row(remote: &Remote, row: &PanelRow, cx: &mut Context<RepoView>) -> AnyElement {
    let muted = shell::quiet_text(cx);
    let line = match row {
        PanelRow::Folder(folder) => folder_line(folder, cx),
        _ => line(
            ElementId::Name(format!("remote:{}", remote.name).into()),
            1,
            cx,
        )
        .w_full()
        .overflow_hidden()
        .child(row_icon(
            icons::REMOTE,
            section_color(SectionKind::Remote, cx),
        ))
        .child(div().flex_none().child(remote.name.clone()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(t!("remote.not_fetched").into_owned()),
        ),
    };
    let tip = remote_summary(remote);
    let entity = cx.entity().downgrade();
    let remote = remote.clone();
    line.test_support()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .context_menu(move |menu, _, cx| remote_entries(menu, &remote, &entity, cx))
        .into_any_element()
}

/// Entries that act on a remote.
fn remote_entries(
    menu: PopupMenu,
    remote: &Remote,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let copied = remote.address().map(|a| safe_to_copy(a).into_owned());
    let fetch = RepoCommand::FetchFrom(remote.name.clone());
    let menu = section_entries(menu, [fetch], view, cx).item(
        PopupMenuItem::new(t!("remote.copy_address"))
            .disabled(copied.is_none())
            .on_click(move |_, _, cx| {
                let copied = copied.clone().unwrap_or_default();
                cx.write_to_clipboard(ClipboardItem::new_string(copied));
            }),
    );
    let menu = change_entries(menu.separator(), remote, view).separator();
    section_entries(menu, [RepoCommand::AddRemote], view, cx)
}

/// Entries of the Remote section: add one, or fetch from them all.
fn remotes_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let commands = [RepoCommand::AddRemote, RepoCommand::Fetch];
    section_entries(menu, commands, view, cx)
}

/// What a submodule needs, as its badge says it; nothing when it is up to date.
pub(super) fn submodule_badge(sub: &Submodule) -> Option<String> {
    let text = match sub.state() {
        SubmoduleState::UpToDate => return None,
        SubmoduleState::Missing => t!("worktree.missing"),
        SubmoduleState::NotInitialized => t!("submodule.state.not_initialized"),
        SubmoduleState::Modified => t!("submodule.state.modified"),
        SubmoduleState::Conflict => t!("submodule.state.conflict"),
        SubmoduleState::OtherCommit => t!("submodule.state.other_commit"),
    };
    let arrows = match (sub.state(), sub.relation) {
        (SubmoduleState::OtherCommit, Some((ahead, behind))) => {
            let ahead = (ahead > 0).then(|| format!(" ↑{ahead}"));
            let behind = (behind > 0).then(|| format!(" ↓{behind}"));
            format!(
                "{}{}",
                ahead.unwrap_or_default(),
                behind.unwrap_or_default()
            )
        }
        _ => String::new(),
    };
    Some(format!("{text}{arrows}"))
}

/// The commits of a submodule, as its row says them in grey.
fn submodule_commits(sub: &Submodule) -> String {
    let short = |id: &Option<fluxio_core::CommitId>| id.as_ref().map(|id| id.short().to_owned());
    match sub.state() {
        SubmoduleState::OtherCommit => t!(
            "submodule.expected_current",
            expected = short(&sub.expected).unwrap_or_default(),
            current = short(&sub.current).unwrap_or_default()
        )
        .into_owned(),
        _ => {
            let parts = [short(&sub.expected), sub.branch.clone()];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
    }
}

/// Everything known about a submodule, one line each.
fn submodule_tip(sub: &Submodule) -> String {
    let mut lines = vec![sub.path.clone(), without_secrets(&sub.url).into_owned()];
    lines.extend(
        sub.branch
            .as_ref()
            .map(|branch| t!("submodule.follows", branch = branch).into_owned()),
    );
    lines.extend(
        sub.expected
            .as_ref()
            .map(|id| t!("submodule.expected", sha = id.short()).into_owned()),
    );
    lines.extend(
        sub.current
            .as_ref()
            .map(|id| t!("submodule.current", sha = id.short()).into_owned()),
    );
    lines.extend(submodule_badge(sub));
    lines.join("\n")
}

/// A submodule: its folder, its commits, then what it needs.
fn submodule_row(sub: &Submodule, cx: &mut Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let muted = shell::quiet_text(cx);
    let state = sub.state();
    let badge_color = match state {
        SubmoduleState::Conflict => theme.danger,
        SubmoduleState::OtherCommit | SubmoduleState::Modified => theme.warning,
        _ => muted,
    };
    let tip = submodule_tip(sub);
    let path = sub.path.clone();
    let opened = path.clone();
    let entity = cx.entity().downgrade();
    let missing = state == SubmoduleState::Missing;
    let openable = sub.initialized && !missing;
    let url = sub.url.clone();
    let update = match sub.initialized && !missing {
        true => t!("submodule.update"),
        false => t!("submodule.initialize"),
    };
    let needs_update = state != SubmoduleState::UpToDate;
    let badge = submodule_badge(sub);
    line(ElementId::Name(format!("submodule:{path}").into()), 1, cx)
        .test_support()
        .aria_label(path.clone())
        .w_full()
        .overflow_hidden()
        .gap_2()
        .when(state != SubmoduleState::UpToDate, |row| {
            row.font_weight(FontWeight::BOLD)
        })
        .when(missing, |row| row.italic().text_color(muted))
        .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                view.open_submodule(&opened, cx);
            }
        }))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(div().flex_none().child(path.clone()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::NORMAL)
                .text_color(muted)
                .child(submodule_commits(sub)),
        )
        .children(badge.map(|badge| {
            div()
                .id(ElementId::Name(format!("submodule-state:{path}").into()))
                .test_support()
                .aria_label(badge.clone())
                .flex_none()
                .px_1()
                .rounded_sm()
                .text_xs()
                .text_color(badge_color)
                .bg(cx.theme().secondary)
                .child(badge)
        }))
        .context_menu(move |menu, _, cx| {
            let (open, opened) = (entity.clone(), path.clone());
            let folder = entity
                .upgrade()
                .map(|view| view.read(cx).submodule_folder(&path));
            let folder = folder.unwrap_or_default();
            let (revealed, copied) = (folder.clone(), folder.display().to_string());
            let url = url.clone();
            let (updated, update_path) = (entity.clone(), path.clone());
            let (removed, removed_path) = (entity.clone(), path.clone());
            menu.item(
                PopupMenuItem::new(t!("worktree.open_tab"))
                    .disabled(!openable)
                    .on_click(move |_, _, cx| {
                        let _ = open.update(cx, |view, cx| view.open_submodule(&opened, cx));
                    }),
            )
            .item(
                PopupMenuItem::new(update.clone())
                    .disabled(!needs_update)
                    .on_click(move |_, _, cx| {
                        let paths = vec![update_path.clone()];
                        let _ = updated.update(cx, |view, cx| view.update_submodules(paths, cx));
                    }),
            )
            .separator()
            .item(
                PopupMenuItem::new(reveal_entry(cx))
                    .disabled(missing)
                    .on_click(move |_, _, cx| reveal(&revealed, cx)),
            )
            .item(
                PopupMenuItem::new(t!("file_menu.copy_path")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }),
            )
            .item(
                PopupMenuItem::new(t!("submodule.copy_url")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new(t!("submodule.remove.menu")).on_click(move |_, window, cx| {
                    let _ = removed.update(cx, |view, cx| {
                        view.ask_remove_submodule(&removed_path, window, cx)
                    });
                }),
            )
        })
        .into_any_element()
}

/// A worktree: what it has checked out, then its folder.
fn worktree_row(worktree: &Worktree, current: bool, cx: &mut Context<RepoView>) -> AnyElement {
    let muted = shell::quiet_text(cx);
    let path = worktree.path.clone();
    let shown_path = home_path(&path);
    let mut tip = vec![path.display().to_string(), worktree_label(worktree)];
    tip.extend(
        worktree
            .lock
            .as_ref()
            .map(|reason| match reason.is_empty() {
                true => t!("worktree.locked_no_reason").into_owned(),
                false => t!("worktree.locked_tip", reason = reason).into_owned(),
            }),
    );
    tip.extend(
        worktree
            .missing
            .then(|| t!("worktree.missing").into_owned()),
    );
    let tip = tip.join("\n");
    let opened = path.clone();
    let entity = cx.entity().downgrade();
    let menu_path = path.clone();
    let removed = worktree.clone();
    let (missing, locked) = (worktree.missing, worktree.lock.is_some());
    line(
        ElementId::Name(format!("worktree:{}", path.display()).into()),
        1,
        cx,
    )
    .test_support()
    .aria_label(path.display().to_string())
    .w_full()
    .overflow_hidden()
    .gap_2()
    .when(current, |row| row.font_weight(FontWeight::BOLD))
    .when(missing, |row| row.italic().text_color(muted))
    .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
        if event.click_count() == 2 {
            view.open_worktree(&opened, cx);
        }
    }))
    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    .child(div().flex_none().child(worktree_label(worktree)))
    .when(worktree.main, |row| {
        row.child(
            div()
                .flex_none()
                .px_1()
                .rounded_sm()
                .text_xs()
                .bg(cx.theme().secondary)
                .child(t!("worktree.main").into_owned()),
        )
    })
    .when(locked, |row| {
        row.child(Icon::new(icons::LOCK).xsmall().text_color(muted))
    })
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(muted)
            .child(match missing {
                true => t!("worktree.missing").into_owned(),
                false => shown_path,
            }),
    )
    .context_menu(move |menu, _, cx| {
        let (open, revealed) = (entity.clone(), menu_path.clone());
        let opened = menu_path.clone();
        let copied = menu_path.display().to_string();
        let menu = menu
            .item(
                PopupMenuItem::new(t!("worktree.open_tab"))
                    .disabled(current || missing)
                    .on_click(move |_, _, cx| {
                        let _ = open.update(cx, |view, cx| view.open_worktree(&opened, cx));
                    }),
            )
            .item(
                PopupMenuItem::new(reveal_entry(cx))
                    .disabled(missing)
                    .on_click(move |_, _, cx| reveal(&revealed, cx)),
            )
            .item(
                PopupMenuItem::new(t!("file_menu.copy_path")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }),
            );
        let menu = lock_entry(menu, &removed, &entity);
        remove_entries(menu, &removed, current, &entity)
    })
    .into_any_element()
}

/// Keeping git from deleting a linked worktree, or letting it again; it says why it is locked.
fn lock_entry(menu: PopupMenu, worktree: &Worktree, view: &WeakEntity<RepoView>) -> PopupMenu {
    // Git never deletes the main one.
    if worktree.main {
        return menu;
    }
    let (view, locked) = (view.clone(), worktree.clone());
    let item = match &worktree.lock {
        None => PopupMenuItem::new(t!("worktree.lock.menu")).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| view.ask_lock_worktree(&locked, window, cx));
        }),
        Some(reason) => {
            let label = match reason.is_empty() {
                true => t!("worktree.unlock").into_owned(),
                false => format!("{} — {reason}", t!("worktree.unlock")),
            };
            PopupMenuItem::new(label).on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.unlock_worktree(&locked, cx));
            })
        }
    };
    menu.separator().item(item)
}

/// Deleting a linked worktree, or forgetting it once its folder is gone.
fn remove_entries(
    menu: PopupMenu,
    worktree: &Worktree,
    current: bool,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    if worktree.main || current {
        return menu;
    }
    let view = view.clone();
    if worktree.missing {
        let item = PopupMenuItem::new(t!("worktree.prune.menu"))
            .disabled(worktree.lock.is_some())
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.prune_worktrees(cx));
            });
        return menu.separator().item(item);
    }
    let worktree = worktree.clone();
    let item = PopupMenuItem::new(t!("worktree.remove.menu")).on_click(move |_, window, cx| {
        let _ = view.update(cx, |view, cx| {
            view.ask_remove_worktree(&worktree, window, cx)
        });
    });
    menu.separator().item(item)
}

/// Entries of a section: the commands about what it lists.
fn section_entries(
    menu: PopupMenu,
    commands: impl IntoIterator<Item = RepoCommand>,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let items = commands.into_iter();
    let items = items.filter_map(|command| item_of(view, command, cx));
    items.fold(menu, PopupMenu::item)
}

/// Entries of the Worktrees section: a new one on HEAD.
fn worktrees_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let commands = [RepoCommand::NewWorktree, RepoCommand::PruneWorktrees];
    section_entries(menu, commands, view, cx)
}

/// Entries of the Submodules section: update or synchronize them all.
fn submodules_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let menu = section_entries(menu, [RepoCommand::AddSubmodule], view, cx).separator();
    let all = [RepoCommand::UpdateSubmodules, RepoCommand::SyncSubmodules];
    section_entries(menu, all, view, cx)
}

/// Entries of the Tags section: a tag on HEAD.
fn tags_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let remotes = view.upgrade().map(|view| view.read(cx).remotes());
    let push = remotes.unwrap_or_default().into_iter();
    let menu = section_entries(menu, push.map(RepoCommand::PushTags), view, cx);
    section_entries(menu.separator(), [RepoCommand::NewTag], view, cx)
}

/// Entries that act on a stash.
pub(super) fn stash_entries(
    menu: PopupMenu,
    stash: &GitRef,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    type Action = fn(&mut RepoView, &GitRef, &mut Window, &mut Context<RepoView>);
    let item = |key: &str, action: Action| {
        let (view, stash) = (view.clone(), stash.clone());
        PopupMenuItem::new(t!(key)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| action(view, &stash, window, cx));
        })
    };
    menu.item(item("stash.pop.menu", |view, stash, _, cx| {
        let stash = stash.target.clone();
        view.run_action(GitAction::StashPop { stash }, cx)
    }))
    .item(item("stash.apply.menu", |view, stash, _, cx| {
        let stash = stash.target.clone();
        view.run_action(GitAction::StashApply { stash }, cx)
    }))
    .item(item("stash.rename.menu", |view, stash, window, cx| {
        view.ask_rename_stash(stash, window, cx)
    }))
    .item(stash_export(stash, view))
    .item(item("stash.drop.menu", |view, stash, window, cx| {
        view.ask_drop(stash, window, cx)
    }))
}

pub(super) fn line(id: ElementId, depth: usize, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = cx.theme().list_hover;
    let guide = shell::quiet_text(cx).opacity(0.3);
    let folders = depth.saturating_sub(1);
    div()
        .id(id)
        .relative()
        .h(zoomed(skin(cx).ref_row))
        .w_full()
        .pl(zoomed(10.0 + INDENT * folders as f32))
        .pr(zoomed(10.))
        .rounded(zoomed(skin(cx).row_radius))
        .flex()
        .items_center()
        .gap_2()
        .text_size(zoomed(skin(cx).text))
        .hover(move |row| row.bg(hover))
        .truncate()
        // One line under the icon of each folder the row is in.
        .children((0..folders).map(|folder| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(zoomed(17.0 + INDENT * folder as f32))
                .w(px(1.))
                .bg(guide)
        }))
}
