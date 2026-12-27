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
    AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, FontWeight, Hsla,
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
use super::theme::{lane_hsla, selection, skin};
use super::{gitflow_rows, roomy, scrolling, toolbar, zoomed};
use crate::i18n::edit_menu;
use crate::model::format::{remote_summary, tag_summary};
use crate::model::ref_tree::{
    PanelRow, SectionKind, folder_key, remote_of_folder, section_label, section_title,
    worktree_label,
};
use crate::open_with::{reveal, reveal_entry};

const INDENT: f32 = 14.0;
/// Space on both sides of the rows.
const ROW_INSET: f32 = 10.0;

pub fn render(view: &mut RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let rows = view.refs_rows(cx);
    let sizes = Rc::new(vec![
        size(px(1.), px(skin(cx).ref_row * view.zoom()));
        rows.len()
    ]);
    let list = v_virtual_list(
        cx.entity(),
        "refs-rows",
        sizes,
        move |view, range, _, cx| {
            let rows = view.cached_refs_rows();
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
                    let (row, tint) = (&rows[i], tint(view, &rows[i], cx));
                    let shown = match remote_of(&remotes, row) {
                        Some(remote) => remote_row(remote, row, tint, cx),
                        None => render_row(
                            row,
                            tint,
                            counts(row),
                            tip(row),
                            &hidden,
                            marks(row, cx),
                            cx,
                        ),
                    };
                    match row {
                        PanelRow::Section { .. } => shown,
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

/// Color of the icon of a row: the lane of its branch in the graph, or of the first branch of its
/// folder.
fn tint(view: &RepoView, row: &PanelRow, cx: &App) -> Hsla {
    let muted = shell::quiet_text(cx);
    let Some(snapshot) = view.snapshot() else {
        return muted;
    };
    let target = match row {
        PanelRow::Leaf { git_ref, .. } => Some(&git_ref.target),
        PanelRow::Folder { key, .. } => {
            let holds = |r: &&GitRef| {
                let kind = match r.kind {
                    RefKind::LocalBranch => SectionKind::Local,
                    RefKind::RemoteBranch { .. } => SectionKind::Remote,
                    RefKind::Tag => SectionKind::Tags,
                    _ => return false,
                };
                folder_key(kind, &r.name)
                    .strip_prefix(key.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            };
            snapshot.refs.iter().find(holds).map(|r| &r.target)
        }
        _ => None,
    };
    let row = target.and_then(|id| snapshot.row_of(id));
    row.map_or(muted, |row| lane_hsla(snapshot.rows[row].lane, cx))
}

fn row_icon(icon: IconName, tint: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .child(Icon::new(icon).small().text_color(tint))
}

/// The remote a row stands for.
fn remote_of<'a>(remotes: &'a [Remote], row: &PanelRow) -> Option<&'a Remote> {
    match row {
        PanelRow::Folder { key, .. } => remote_of_folder(remotes, key),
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
    let label = t!("branches.pick_merged");
    div()
        .id("pick-merged")
        .test_support()
        .aria_label(label.clone())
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
    tint: Hsla,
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
                    format!("section:{}", section_title(kind)).into(),
                ))
                .test_support()
                .aria_label(format!("{label} {count}"))
                .h(zoomed(skin(cx).ref_row))
                .w_full()
                .px(zoomed(ROW_INSET + 10.))
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(muted)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_section(kind, cx)))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("section-title:{}", section_title(kind)).into(),
                        ))
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label)
                        .when(*collapsed, |title| {
                            title.child(Icon::new(icons::FOLDED).xsmall())
                        }),
                )
                .map(|row| match has_merged {
                    true => row.child(merged_button(cx)),
                    false => row.child(count.to_string()),
                });
            match kind {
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
        PanelRow::Folder {
            key,
            name,
            depth,
            expanded,
        } => folder_line(key, name, *depth, *expanded, tint, cx)
            .test_support()
            .into_any_element(),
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
            let colors = LabelColors::of_lane(tint, *is_head, cx);
            let tint = vivid.unwrap_or(tint);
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
        // The settings no longer name it.
        PanelRow::Remote(name) => line("remote-gone".into(), 1, cx)
            .child(name.clone())
            .into_any_element(),
    }
}

fn folder_line(
    key: &str,
    name: &str,
    depth: usize,
    expanded: bool,
    tint: Hsla,
    cx: &mut Context<RepoView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let toggled = key.to_owned();
    // The first folders of the remote section are the remotes.
    let is_remote = depth == 1 && key.starts_with(section_title(SectionKind::Remote));
    let icon = match is_remote {
        true => icons::REMOTE,
        false => icons::FOLDER,
    };
    line(ElementId::Name(format!("folder:{key}").into()), depth, cx)
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_folder(&toggled, cx)))
        .child(row_icon(icon, tint))
        .child(div().min_w_0().truncate().child(name.to_owned()))
        .when(!expanded, |row| {
            row.child(
                Icon::new(icons::FOLDED)
                    .xsmall()
                    .text_color(shell::quiet_text(cx)),
            )
        })
}

/// A remote: the folder of its branches, or its name alone before the first fetch.
fn remote_row(
    remote: &Remote,
    row: &PanelRow,
    tint: Hsla,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let muted = shell::quiet_text(cx);
    let line = match row {
        PanelRow::Folder {
            key,
            name,
            depth,
            expanded,
        } => folder_line(key, name, *depth, *expanded, tint, cx),
        _ => line(
            ElementId::Name(format!("remote:{}", remote.name).into()),
            1,
            cx,
        )
        .w_full()
        .overflow_hidden()
        .child(row_icon(icons::REMOTE, tint))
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

fn line(id: ElementId, depth: usize, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = cx.theme().list_hover;
    div()
        .id(id)
        .h(zoomed(skin(cx).ref_row))
        .w_full()
        .pl(zoomed(10.0 + INDENT * depth.saturating_sub(1) as f32))
        .pr(zoomed(10.))
        .rounded(zoomed(skin(cx).row_radius))
        .flex()
        .items_center()
        .gap_2()
        .text_size(zoomed(skin(cx).text))
        .hover(move |row| row.bg(hover))
        .truncate()
}
