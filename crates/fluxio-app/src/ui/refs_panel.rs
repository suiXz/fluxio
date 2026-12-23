use std::collections::HashSet;
use std::rc::Rc;

use fluxio_core::{
    GitRef, RefKind, Remote, Submodule, SubmoduleState, Worktree, safe_to_copy, without_secrets,
};
use fluxio_git::actions::GitAction;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, FontWeight, TestSupportExt,
    WeakEntity, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::icons;
use super::notifications::home_path;
use super::picking::pick_menu;
use super::remote_actions::{add_entry, change_entries};
use super::repo_view::RepoView;
use super::tag_actions::{push_tags_entries, tag_entries};
use super::worktree_actions::WorktreeSource;
use super::{scrolling, toolbar, zoomed};
use crate::i18n::edit_menu;
use crate::model::format::{remote_summary, tag_summary};
use crate::model::ref_tree::{
    PanelRow, SectionKind, remote_of_folder, section_label, section_title, worktree_label,
};

const INDENT: f32 = 12.0;
const ROW: f32 = 24.0;

pub fn render(view: &mut RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let rows = view.refs_rows(cx);
    let sizes = Rc::new(vec![size(px(1.), px(ROW * view.zoom())); rows.len()]);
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
            let remotes = view.snapshot().map(|s| s.remotes.clone());
            let remotes = remotes.unwrap_or_default();
            range
                .map(|i| match remote_of(&remotes, &rows[i]) {
                    Some(remote) => remote_row(remote, &rows[i], cx),
                    None => render_row(&rows[i], counts(&rows[i]), tip(&rows[i]), &hidden, cx),
                })
                .collect()
        },
    );

    div()
        .id("refs-panel")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .bg(cx.theme().sidebar)
        .child(
            div().p_2().child(
                Input::new(&view.refs_filter)
                    .id("refs-filter")
                    .context_menu(edit_menu),
            ),
        )
        .child(scrolling("refs-scroll", list, &view.refs_scroll, px(0.)))
        .into_any_element()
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

fn render_row(
    row: &PanelRow,
    counts: Option<String>,
    tip: Option<String>,
    hidden: &HashSet<String>,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    match row {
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
                .h(zoomed(ROW))
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(muted)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_section(kind, cx)))
                .child(format!(
                    "{} {}",
                    if *collapsed { "▸" } else { "▾" },
                    label.to_uppercase()
                ))
                .child(count.to_string());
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
                    row.context_menu(move |menu, _, _| submodules_section_entries(menu, &entity))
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
        } => folder_line(key, name, *depth, *expanded, cx)
            .test_support()
            .into_any_element(),
        PanelRow::Leaf {
            git_ref,
            name,
            depth,
            is_head,
        } => {
            let target = git_ref.clone();
            let (menu_ref, is_current) = (git_ref.clone(), *is_head);
            let ref_name = git_ref.name.clone();
            let full_name = git_ref.full_name.clone();
            let is_hidden = hidden.contains(&git_ref.name);
            let busy = git_ref.kind == RefKind::LocalBranch && tip.is_some();
            let entity = cx.entity().downgrade();
            let label = if *is_head {
                format!("✓ {name}")
            } else {
                name.clone()
            };
            line(
                ElementId::Name(format!("ref:{}", git_ref.name).into()),
                *depth,
            )
            .test_support()
            .aria_label(git_ref.name.clone())
            .when(*is_head, |row| row.font_weight(FontWeight::BOLD))
            .when(is_hidden, |row| row.text_color(muted).line_through())
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    view.switch_to(&target, cx);
                } else {
                    view.reveal_ref(&target, window, cx);
                }
            }))
            .when_some(tip, |row, tip| {
                row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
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
                    .text_color(muted)
                    .child(counts)
            }))
            .context_menu(move |menu, _, cx| {
                let menu = branch_entries(menu, &menu_ref, is_current, &entity, cx);
                let merges = matches!(
                    menu_ref.kind,
                    RefKind::LocalBranch | RefKind::RemoteBranch { .. }
                );
                let merge = entity
                    .upgrade()
                    .filter(|_| merges && !is_current)
                    .map(|view| {
                        let view = view.read(cx);
                        view.merge_entry(&menu_ref.target, Some(menu_ref.name.clone()))
                    });
                let rebases = entity
                    .upgrade()
                    .filter(|_| merges && !is_current)
                    .map(|view| view.read(cx).rebase_onto_entries(&menu_ref))
                    .unwrap_or_default();
                let entries: Vec<_> = merge.into_iter().chain(rebases).collect();
                let menu = match entries.is_empty() {
                    false => pick_menu(menu, entries, &entity).separator(),
                    true => menu,
                };
                let item = |key: &str, action: fn(&mut RepoView, &str, &mut Context<RepoView>)| {
                    let (entity, name) = (entity.clone(), ref_name.clone());
                    PopupMenuItem::new(t!(key)).on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| action(view, &name, cx));
                    })
                };
                let menu = if is_hidden {
                    menu.item(item("refs_menu.show", RepoView::show_ref))
                } else {
                    menu.item(item("refs_menu.hide", RepoView::hide_ref))
                };
                let reflog = (entity.clone(), ref_name.clone());
                let (entity, full_name) = (entity.clone(), full_name.clone());
                menu.item(item("refs_menu.show_only", RepoView::show_only_ref))
                    .separator()
                    .item(
                        PopupMenuItem::new(t!("refs_menu.compare_with_head")).on_click(
                            move |_, _, cx| {
                                let _ = entity
                                    .update(cx, |view, cx| view.compare_with_head(&full_name, cx));
                            },
                        ),
                    )
                    .when(merges, |menu| {
                        let (entity, name) = reflog;
                        let label = t!("reflog.menu_branch", name = name);
                        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ =
                                entity.update(cx, |view, cx| view.open_reflog(&name, window, cx));
                        }))
                    })
            })
            .into_any_element()
        }
        PanelRow::Worktree { worktree, current } => worktree_row(worktree, *current, cx),
        PanelRow::Submodule(sub) => submodule_row(sub, cx),
        // The settings no longer name it.
        PanelRow::Remote(name) => line("remote-gone".into(), 1)
            .child(name.clone())
            .into_any_element(),
    }
}

fn folder_line(
    key: &str,
    name: &str,
    depth: usize,
    expanded: bool,
    cx: &mut Context<RepoView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let toggled = key.to_owned();
    line(ElementId::Name(format!("folder:{key}").into()), depth)
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_folder(&toggled, cx)))
        .child(format!("{} {name}", if expanded { "▾" } else { "▸" }))
}

/// A remote: the folder of its branches, or its name alone before the first fetch.
fn remote_row(remote: &Remote, row: &PanelRow, cx: &mut Context<RepoView>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let line = match row {
        PanelRow::Folder {
            key,
            name,
            depth,
            expanded,
        } => folder_line(key, name, *depth, *expanded, cx),
        _ => line(ElementId::Name(format!("remote:{}", remote.name).into()), 1)
            .w_full()
            .overflow_hidden()
            .gap_2()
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
    let menu = menu
        .item(fetch_entry(
            t!("remote.fetch", name = remote.name).into_owned(),
            Some(remote.name.clone()),
            view,
            cx,
        ))
        .item(
            PopupMenuItem::new(t!("remote.copy_address"))
                .disabled(copied.is_none())
                .on_click(move |_, _, cx| {
                    let copied = copied.clone().unwrap_or_default();
                    cx.write_to_clipboard(ClipboardItem::new_string(copied));
                }),
        );
    change_entries(menu.separator(), remote, view)
        .separator()
        .item(add_entry(view))
}

/// Entries of the Remote section: add one, or fetch from them all.
fn remotes_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    menu.item(add_entry(view))
        .item(fetch_entry(t!("fetch.menu").into_owned(), None, view, cx))
}

/// Fetches from `remote`, or from them all; off while git works or without any remote.
fn fetch_entry(
    label: String,
    remote: Option<String>,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenuItem {
    let ready = view.upgrade().is_some_and(|view| {
        let view = view.read(cx);
        !view.is_acting() && !view.remotes().is_empty()
    });
    let view = view.clone();
    PopupMenuItem::new(label)
        .disabled(!ready)
        .on_click(move |_, _, cx| {
            let fetch = GitAction::Fetch {
                remote: remote.clone(),
            };
            let _ = view.update(cx, |view, cx| view.run_action(fetch, cx));
        })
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
    let muted = theme.muted_foreground;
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
    line(ElementId::Name(format!("submodule:{path}").into()), 1)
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
            let (reveal, copied) = (folder.clone(), folder.display().to_string());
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
                PopupMenuItem::new(t!("worktree.reveal"))
                    .disabled(missing)
                    .on_click(move |_, _, _| reveal_in_finder(&reveal)),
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
    let muted = cx.theme().muted_foreground;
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
    .context_menu(move |menu, _, _| {
        let (open, reveal) = (entity.clone(), menu_path.clone());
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
                PopupMenuItem::new(t!("worktree.reveal"))
                    .disabled(missing)
                    .on_click(move |_, _, _| reveal_in_finder(&reveal)),
            )
            .item(
                PopupMenuItem::new(t!("file_menu.copy_path")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }),
            );
        remove_entries(menu, &removed, current, &entity)
    })
    .into_any_element()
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

/// Shows a folder in the file manager of the system.
fn reveal_in_finder(path: &std::path::Path) {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg("-R");
        command
    } else {
        std::process::Command::new("xdg-open")
    };
    let _ = command.arg(path).spawn();
}

/// Entries that act on a branch; a tag can only be the start of a new one.
fn branch_entries(
    menu: PopupMenu,
    git_ref: &GitRef,
    is_current: bool,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    if git_ref.kind == RefKind::Stash {
        return stash_entries(menu, git_ref, view).separator();
    }
    if git_ref.kind == RefKind::Tag {
        return tag_entries(menu, &git_ref.name, &git_ref.target, view, cx).separator();
    }
    type Action = fn(&mut RepoView, &GitRef, &mut Window, &mut Context<RepoView>);
    let item = |key: &str, action: Action| {
        let (view, git_ref) = (view.clone(), git_ref.clone());
        PopupMenuItem::new(t!(key)).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| action(view, &git_ref, window, cx));
        })
    };
    let is_local = git_ref.kind == RefKind::LocalBranch;
    let busy = view
        .upgrade()
        .and_then(|v| v.read(cx).busy_worktree(git_ref));
    let busy_here = busy.is_some() && is_local;
    let menu = match &busy {
        Some(path) => {
            let (view, path) = (view.clone(), path.clone());
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let label = t!("worktree.go_to", name = name.unwrap_or_default());
            menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.open_worktree(&path, cx));
            }))
        }
        None => {
            let switch = item("refs_menu.switch", |view, r, _, cx| view.switch_to(r, cx));
            menu.item(switch.disabled(is_current))
        }
    };
    menu.item(item("branch.create.menu", |view, r, window, cx| {
        view.ask_new_branch(r.target.clone(), window, cx)
    }))
    .when(git_ref.kind != RefKind::Tag, |menu| {
        menu.item(item("tag.create.menu", |view, r, window, cx| {
            view.ask_new_tag(r.target.clone(), window, cx)
        }))
    })
    .when_some(
        view.upgrade()
            .and_then(|v| v.read(cx).worktree_source(git_ref)),
        |menu, source| {
            let (view, name) = (view.clone(), git_ref.name.clone());
            let label = t!("worktree.create.menu_branch", name = name);
            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let source = source.clone();
                let _ = view.update(cx, |view, cx| view.ask_new_worktree(source, window, cx));
            }))
        },
    )
    .when(is_local, |menu| {
        let delete = item("refs_menu.delete", |view, r, window, cx| {
            view.ask_delete(&r.name, window, cx)
        });
        let rename = item("refs_menu.rename", |view, r, window, cx| {
            view.ask_rename(&r.name, window, cx)
        });
        menu.item(rename.disabled(busy_here))
            .item(delete.disabled(is_current || busy_here))
    })
    .separator()
}

/// Entries of the Worktrees section: a new one on HEAD.
fn worktrees_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let prunable = view
        .upgrade()
        .is_some_and(|v| v.read(cx).has_prunable_worktree());
    let pruned = view.clone();
    let prune = PopupMenuItem::new(t!("worktree.prune.section"))
        .disabled(!prunable)
        .on_click(move |_, _, cx| {
            let _ = pruned.update(cx, |view, cx| view.prune_worktrees(cx));
        });
    let view = view.clone();
    let menu = menu.item(PopupMenuItem::new(t!("worktree.create.menu")).on_click(
        move |_, window, cx| {
            let _ = view.update(cx, |view, cx| {
                if let Some(at) = view.snapshot().and_then(|s| s.head.target().cloned()) {
                    view.ask_new_worktree(WorktreeSource::Commit(at), window, cx);
                }
            });
        },
    ));
    menu.item(prune)
}

/// Entries of the Submodules section: update or synchronize them all.
fn submodules_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>) -> PopupMenu {
    let (added, updated, synced) = (view.clone(), view.clone(), view.clone());
    menu.item(
        PopupMenuItem::new(t!("submodule.add.menu")).on_click(move |_, window, cx| {
            let _ = added.update(cx, |view, cx| view.ask_new_submodule(window, cx));
        }),
    )
    .separator()
    .item(
        PopupMenuItem::new(t!("submodule.update_all")).on_click(move |_, _, cx| {
            let _ = updated.update(cx, |view, cx| view.update_submodules(Vec::new(), cx));
        }),
    )
    .item(
        PopupMenuItem::new(t!("submodule.sync")).on_click(move |_, _, cx| {
            let _ = synced.update(cx, |view, cx| view.sync_submodules(cx));
        }),
    )
}

/// Entries of the Tags section: a tag on HEAD.
fn tags_section_entries(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let menu = push_tags_entries(menu, view, cx).separator();
    let view = view.clone();
    menu.item(
        PopupMenuItem::new(t!("tag.create.on_head")).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| {
                if let Some(at) = view.snapshot().and_then(|s| s.head.target().cloned()) {
                    view.ask_new_tag(at, window, cx);
                }
            });
        }),
    )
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
    .item(item("stash.drop.menu", |view, stash, window, cx| {
        view.ask_drop(stash, window, cx)
    }))
}

fn line(id: ElementId, depth: usize) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(zoomed(ROW))
        .pl(zoomed(8.0 + INDENT * depth as f32))
        .pr_2()
        .flex()
        .items_center()
        .text_sm()
        .truncate()
}
