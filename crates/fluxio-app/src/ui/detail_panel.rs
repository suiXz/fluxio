use std::path::Path;
use std::rc::Rc;

use fluxio_core::{ChangeArea, ChangeStatus, FileChange, RefKind, SigningKind, TagInfo};
use fluxio_git::signature::{Checked, Verdict};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, FontWeight, Hsla, Modifiers,
    SharedString, TestSupportExt, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

/// A longer message scrolls, to leave room for the files.
const MAX_MESSAGE_HEIGHT: f32 = 240.0;

use super::branch_picks;
use super::commit_files;
use super::file_history;
use super::file_picks;
use super::file_tree::{FilePlace, folder_row, indent, layout_switch};
use super::file_versions::FileVersions;
use super::folders_prompt::receive_entry;
use super::icons;
use super::on_demand;
use super::outside::file_entry;
use super::patch_export::entry;
use super::reflog_panel;
use super::repo_view::{Comparison, RepoView};
use super::signing_form::short_id;
use super::stash_files;
use super::theme::{muted_on, selection, skin};
use super::working::small_button;
use super::{PANEL_PADDING, scrolling, selection_panel, working, zoomed};
use crate::model::file_tree::TreeRow;
use crate::model::format::{
    display_summary, full_date, initials, short_tag_message, size_text, tagged_by,
};
use crate::model::search::is_found;
use crate::open_with::{AppKind, containing_folder, current_app, working_file};
use crate::settings::FileLayout;

/// Summary of the changes in the current language, e.g. "1 added, 2 modified".
pub fn changes_summary(changes: &[FileChange]) -> String {
    let count = |status| changes.iter().filter(|c| c.status == status).count();
    [
        (ChangeStatus::Added, "added"),
        (ChangeStatus::Modified, "modified"),
        (ChangeStatus::Deleted, "deleted"),
        (ChangeStatus::Renamed, "renamed"),
    ]
    .into_iter()
    .filter_map(|(status, name)| match count(status) {
        0 => None,
        n => {
            let form = if n == 1 { "one" } else { "other" };
            Some(t!(format!("detail.{name}.{form}"), count = n).into_owned())
        }
    })
    .collect::<Vec<_>>()
    .join(", ")
}

pub(super) fn status_mark(status: ChangeStatus) -> &'static str {
    match status {
        ChangeStatus::Added => "A",
        ChangeStatus::Modified => "M",
        ChangeStatus::Deleted => "D",
        ChangeStatus::Renamed => "R",
        ChangeStatus::Conflicted => "!",
    }
}

pub(super) fn status_color(status: ChangeStatus, cx: &App) -> Hsla {
    let theme = cx.theme();
    match status {
        ChangeStatus::Added => theme.success,
        ChangeStatus::Modified => theme.warning,
        ChangeStatus::Renamed => theme.link,
        ChangeStatus::Deleted | ChangeStatus::Conflicted => theme.danger,
    }
}

pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let panel = div()
        .id("detail-panel")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .p(zoomed(PANEL_PADDING))
        .rounded(zoomed(skin(cx).panel_radius))
        .bg(theme.sidebar)
        .text_size(zoomed(skin(cx).text));
    if view.has_several_branches() {
        return branch_picks::render(view, panel, cx);
    }
    if let Some(history) = view.file_history() {
        return file_history::render(view, history, panel, cx);
    }
    if let Some(reflog) = view.reflog() {
        return reflog_panel::render(view, reflog, panel, cx);
    }
    if let Some(comparison) = view.comparison() {
        return render_comparison(view, comparison, panel, cx);
    }
    if view.on_working() {
        return working::render_panel(view, panel, cx);
    }
    if view.has_several() {
        return selection_panel::render(view, panel, cx);
    }
    let (Some(snapshot), Some(row)) = (view.snapshot(), view.selected_row()) else {
        return panel.into_any_element();
    };
    let commit = &snapshot.commits[row];
    let is_stash = snapshot.is_stash(row);
    let parents = commit
        .parents
        .iter()
        .map(|p| p.short().to_owned())
        .collect::<Vec<_>>()
        .join(", ");
    let muted = theme.muted_foreground;

    let hash = div()
        .id("detail-hash")
        .test_support()
        .aria_label(commit.id.to_string())
        .text_color(muted)
        .child(t!("detail.commit", sha = commit.id.short()));
    let stash = snapshot
        .refs
        .iter()
        .find(|r| r.kind == RefKind::Stash && r.target == commit.id);
    let rename = stash.cloned().map(|stash| {
        let text = t!("stash.rename.menu");
        small_button(
            "rename-stash".into(),
            text.to_string(),
            text.into_owned(),
            cx,
            move |view, window, cx| view.ask_rename_stash(&stash, window, cx),
        )
    });
    let mut panel = panel
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(hash)
                .children(rename),
        )
        .child(
            div()
                .id("detail-author")
                .test_support()
                .aria_label(commit.author.name.clone())
                .flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .size(zoomed(28.))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(initials(&commit.author.name)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(commit.author.name.clone())
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(full_date(commit.author.time)),
                        ),
                ),
        )
        .when(
            commit.committer.name != commit.author.name
                || commit.committer.time != commit.author.time,
            |panel| {
                panel.child(
                    div()
                        .id("detail-committer")
                        .test_support()
                        .aria_label(commit.committer.name.clone())
                        .text_xs()
                        .text_color(muted)
                        .child(t!(
                            "detail.committed_by",
                            name = commit.committer.name,
                            date = full_date(commit.committer.time)
                        )),
                )
            },
        )
        .children(
            view.detail()
                .filter(|details| details.commit.id == commit.id)
                .and_then(|details| details.signed)
                .map(|kind| signature_line(kind, view.signature(&commit.id), cx)),
        )
        .child(
            div()
                .id("detail-parents")
                .test_support()
                .aria_label(parents.clone())
                .text_xs()
                .text_color(muted)
                .child(t!("detail.parents", parents = parents)),
        )
        .children(
            snapshot
                .tags_on(&commit.id)
                .into_iter()
                .enumerate()
                .map(|(i, tag)| tag_block(i, tag, cx)),
        );

    let Some(details) = view.detail().filter(|d| d.commit.id == commit.id) else {
        return panel
            .child(div().text_color(muted).child("…"))
            .into_any_element();
    };
    let message = display_summary(details.message.trim_end(), is_stash).to_owned();
    panel = panel
        .child(
            div()
                .id("detail-message")
                .test_support()
                .aria_label(message.clone())
                .flex_none()
                .rounded(zoomed(skin(cx).row_radius))
                .bg(theme.background)
                .child(
                    // One scroll position per commit.
                    div()
                        .p_2()
                        .max_h(zoomed(MAX_MESSAGE_HEIGHT))
                        .child(message)
                        .overflow_y_scrollbar()
                        .id(("detail-message-scroll", row)),
                ),
        )
        .children(commit_files::choice(view, &details.changes, cx));
    if view.shows_all_files() {
        return commit_files::render(view, panel, cx);
    }
    panel
        .child(
            div()
                .id("detail-summary")
                .test_support()
                .aria_label(changes_summary(&details.changes))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .child(changes_summary(&details.changes)),
                )
                .child(layout_switch(view, cx)),
        )
        .when(is_stash, |panel| {
            panel.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("stash.take.text")),
            )
        })
        .children(stash_files::take_chosen(view, cx).map(|button| div().flex().child(button)))
        .child(file_list(view, cx))
        .into_any_element()
}

/// What the signature of the commit is worth, with its key.
fn signature_line(kind: SigningKind, checked: Option<&Checked>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let key = || match (checked, kind) {
        (Some(checked), SigningKind::Ssh) if !checked.key.is_empty() => {
            t!("detail.signature.ssh_key", key = checked.key).into_owned()
        }
        (Some(checked), SigningKind::Gpg) if !checked.key.is_empty() => {
            t!("detail.signature.gpg_key", key = short_id(&checked.key)).into_owned()
        }
        _ => String::new(),
    };
    let (icon, color, text, note) = match checked.map(|checked| (checked.verdict, checked)) {
        None => (
            icons::SIGNED,
            muted,
            t!("detail.signature.signed").into_owned(),
            t!("detail.signature.checking").into_owned(),
        ),
        Some((Verdict::Good, checked)) => {
            let by = signer_name(&checked.by);
            let text = t!("detail.signature.by", name = by).into_owned();
            (icons::SIGNED, theme.success, text, key())
        }
        Some((Verdict::Unknown, _)) => {
            let text = t!("detail.signature.unknown").into_owned();
            (icons::SIGNED, muted, text, key())
        }
        Some((Verdict::Expired, _)) => (
            icons::BAD_SIGNATURE,
            theme.warning,
            t!("detail.signature.expired").into_owned(),
            t!("detail.signature.expired_note").into_owned(),
        ),
        Some((Verdict::Revoked, _)) => (
            icons::BAD_SIGNATURE,
            theme.danger,
            t!("detail.signature.bad").into_owned(),
            t!("detail.signature.revoked_note").into_owned(),
        ),
        Some((Verdict::False, _)) => (
            icons::BAD_SIGNATURE,
            theme.danger,
            t!("detail.signature.bad").into_owned(),
            t!("detail.signature.bad_note").into_owned(),
        ),
    };
    div()
        .id("detail-signature")
        .test_support()
        .aria_label(format!("{text}\n{note}"))
        .flex_none()
        .flex()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt(zoomed(2.))
                .child(Icon::new(icon).small().text_color(color)),
        )
        .child(
            div()
                .min_w_0()
                .child(text)
                .child(div().text_xs().text_color(muted).child(note)),
        )
        .into_any_element()
}

/// The email address of who signed, when there is one.
fn signer_name(by: &str) -> &str {
    let email = by
        .rsplit_once('<')
        .and_then(|(_, rest)| rest.strip_suffix('>'));
    email.unwrap_or(by)
}

/// A tag on the commit: its name, and for an annotated one who made it and its message.
fn tag_block(i: usize, tag: &TagInfo, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let annotation = tag.annotation.as_ref();
    let signed = annotation.is_some_and(|a| a.signed);
    div()
        .id(("detail-tag", i))
        .test_support()
        .aria_label(tag.name.clone())
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .child(div().font_weight(FontWeight::BOLD).child(tag.name.clone()))
                .when(signed, |row| {
                    row.child(div().text_xs().text_color(muted).child(t!("tag.signed")))
                }),
        )
        .children(
            annotation
                .and_then(|a| a.tagger.as_ref())
                .map(|tagger| div().text_xs().text_color(muted).child(tagged_by(tagger))),
        )
        .children(annotation.filter(|a| !a.message.is_empty()).map(|a| {
            div()
                .id(("detail-tag-message", i))
                .test_support()
                .aria_label(short_tag_message(&a.message))
                .rounded(zoomed(skin(cx).row_radius))
                .bg(theme.background)
                .p_2()
                .child(short_tag_message(&a.message))
        }))
        .into_any_element()
}

fn file_list(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement {
    let rows = view.file_rows(FilePlace::Commit);
    let sizes = Rc::new(vec![
        size(px(1.), px(skin(cx).file_row * view.zoom()));
        rows.len()
    ]);
    let is_tree = view.file_layout() == FileLayout::Tree;
    let list = v_virtual_list(
        cx.entity(),
        "detail-files",
        sizes,
        move |view, range, _, cx| {
            let row = |i: usize| match &rows[i] {
                TreeRow::Folder(folder) => folder_row(view, FilePlace::Commit, folder.clone(), cx),
                TreeRow::File { index, depth } => {
                    file_row(view, i, *index, is_tree.then_some(*depth), cx)
                }
            };
            range.map(row).collect()
        },
    );
    scrolling(
        "files-scroll",
        list,
        &view.files_scroll,
        px(PANEL_PADDING * view.zoom()),
    )
}

/// Header "base → target" with swap and close, then the files changed between them.
fn render_comparison(
    view: &RepoView,
    comparison: &Comparison,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let (muted, hover, background) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.list_hover, theme.background)
    };
    let title = format!("{} → {}", comparison.base_label, comparison.target_label);
    let button = |id: &'static str, text: &'static str, label: SharedString| {
        div()
            .id(id)
            .test_support()
            .aria_label(label)
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .child(text)
    };
    let header = div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_xs().text_color(muted).child(t!("compare.title")))
                .child(
                    div()
                        .id("compare-title")
                        .test_support()
                        .aria_label(title.clone())
                        .p_2()
                        .rounded(zoomed(skin(cx).row_radius))
                        .bg(background)
                        .truncate()
                        .child(title),
                ),
        )
        .child(
            button("compare-swap", "⇄", t!("compare.swap").into())
                .on_click(cx.listener(|view, _, _, cx| view.swap_comparison(cx))),
        )
        .child(
            button("compare-close", "✕", t!("compare.close").into())
                .on_click(cx.listener(|view, _, _, cx| view.close_comparison(cx))),
        );
    let follows = comparison.follows_disk().then(|| {
        div()
            .id("compare-follows")
            .test_support()
            .text_xs()
            .text_color(muted)
            .child(t!("compare.follows"))
    });
    let panel = panel.child(header).children(follows);
    let Some(changes) = view.listed_changes() else {
        return panel
            .child(div().text_color(muted).child("…"))
            .into_any_element();
    };
    let summary = if changes.is_empty() {
        t!("compare.identical").into_owned()
    } else {
        changes_summary(changes)
    };
    panel
        .child(
            div()
                .id("compare-summary")
                .test_support()
                .aria_label(summary.clone())
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .child(summary),
                )
                .child(layout_switch(view, cx)),
        )
        .child(file_list(view, cx))
        .into_any_element()
}

/// The `i`th row, for the change at `index`.
fn file_row(
    view: &RepoView,
    i: usize,
    index: usize,
    depth: Option<usize>,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let change = view.listed_changes().and_then(|changes| changes.get(index));
    let Some(change) = change else {
        return div().into_any_element();
    };
    let found = is_found(change, view.found_files()).then(|| {
        div()
            .id(("detail-found", i))
            .test_support()
            .aria_label(t!("search.found_file"))
            .flex_none()
            .px_1()
            .rounded_sm()
            .text_xs()
            .bg(cx.theme().warning.opacity(0.25))
            .child(t!("search.found_file"))
            .into_any_element()
    });
    let path = change.path.clone();
    let row = FileRow {
        id: ("detail-file", i).into(),
        has_history: true,
        button: found.or_else(|| stash_files::take_button(view, i, &change.path, cx)),
        area: None,
        chosen: view.is_picked_in_stash(&change.path) || view.is_open_in_commit(&change.path),
        versions: view.listed_versions(change),
        depth,
    };
    change_row(view, row, change, cx, move |view, keys, window, cx| {
        if !keys.secondary(cx) || !view.pick_in_stash(&path, cx) {
            view.open_diff(path.clone(), window, cx)
        }
    })
}

pub(super) struct FileRow {
    pub id: ElementId,
    /// The file was committed at least once: its history and its blame can be read.
    pub has_history: bool,
    /// Button or mark at the end of the row.
    pub button: Option<AnyElement>,
    /// The group of an uncommitted file, whose menu acts on its changes.
    pub area: Option<ChangeArea>,
    pub chosen: bool,
    /// Where the menu can take the file from, in a commit.
    pub versions: Option<FileVersions>,
    /// How deep the file is under its folders, when they have rows of their own.
    pub depth: Option<usize>,
}

/// A changed file: its status, its path and its counts; a click runs `open` with the keys held.
pub(super) fn change_row(
    view: &RepoView,
    row: FileRow,
    change: &FileChange,
    cx: &mut Context<RepoView>,
    open: impl Fn(&mut RepoView, Modifiers, &mut Window, &mut Context<RepoView>) + 'static,
) -> AnyElement {
    let (muted, danger) = (muted_on(row.chosen, cx), cx.theme().danger);
    let (hover, chosen) = (cx.theme().list_hover, selection(cx));
    let conflict = change.status == ChangeStatus::Conflicted;
    let label = match conflict {
        true => format!("{}, {}", change.path, t!("working.conflict")),
        false => change.path.clone(),
    };
    let (has_history, area, versions) = (row.has_history, row.area, row.versions);
    let is_listed = area.is_none() && view.listed_source().is_some();
    // A narrow panel cuts the folder before the name.
    let (folder, name) = change
        .path
        .split_at(change.path.rfind('/').map_or(0, |i| i + 1));
    let folder = match row.depth {
        Some(_) => String::new(),
        None => folder.to_owned(),
    };
    let name = name.to_owned();
    let (entity, menu_path) = (cx.entity().downgrade(), change.path.clone());
    let root = view.path().to_path_buf();
    let shown = change.clone();
    let left_out = view.is_left_out(&change.path);
    div()
        .id(row.id)
        .test_support()
        .aria_label(label)
        .h(zoomed(skin(cx).file_row))
        .w_full()
        .pl(zoomed(8. + indent(row.depth.unwrap_or(0))))
        .pr(zoomed(8.))
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .map(|item| match row.chosen {
            true => item.bg(chosen).aria_selected(true),
            false => item.hover(move |item| item.bg(hover)),
        })
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            open(view, event.modifiers(), window, cx)
        }))
        .flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .w(zoomed(12.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_color(status_color(change.status, cx))
                .child(status_mark(change.status)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .when(!folder.is_empty(), |path| {
                    path.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_start()
                            .text_color(muted)
                            .child(folder),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .when(left_out, |path| path.text_color(muted))
                        .child(name),
                ),
        )
        .when(view.is_submodule(&change.path), |row| {
            let id = ElementId::Name(format!("submodule-mark:{}", change.path).into());
            row.child(
                div()
                    .id(id)
                    .test_support()
                    .flex_none()
                    .child(Icon::new(icons::SUBMODULE).xsmall().text_color(muted)),
            )
        })
        .when(conflict, |row| {
            row.child(
                div()
                    .text_xs()
                    .text_color(danger)
                    .child(t!("working.conflict")),
            )
        })
        .when_some(change.lfs, |row, sizes| {
            let size = sizes.new.or(sizes.old).map(size_text);
            let id = ElementId::Name(format!("lfs:{}", change.path).into());
            row.child(lfs_mark(id, cx))
                .children(size.map(|size| div().text_xs().text_color(muted).child(size)))
        })
        .when(change.is_missing, |row| {
            row.child(on_demand::mark(&change.path, cx))
        })
        .when(
            !change.is_binary && !change.is_missing && !conflict,
            |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("+{} −{}", change.additions, change.deletions)),
                )
            },
        )
        .children(row.button)
        .context_menu(move |menu, window, cx| {
            let (entity, history_path) = (entity.clone(), menu_path.clone());
            let (blame_entity, blame_path) = (entity.clone(), menu_path.clone());
            let copied = menu_path.clone();
            let menu = receive_entry(menu, &entity, &menu_path, cx);
            let (edit_entity, edit_path) = (entity.clone(), menu_path.clone());
            let may_edit = edit_entity.read_with(cx, |view, cx| view.may_edit(&edit_path, cx));
            let may_edit = may_edit.unwrap_or_default();
            let menu = match area {
                Some(area) => match file_picks::menu(menu, &entity, area, &menu_path, window, cx) {
                    (menu, true) => return menu,
                    (menu, false) => menu.separator(),
                },
                None => menu,
            };
            let menu = match &versions {
                Some(versions) => versions.menu(menu, &entity).separator(),
                None => menu,
            };
            let outside = entity
                .upgrade()
                .and_then(|view| file_entry(view.read(cx), &entity, area, &shown, cx));
            let menu = menu.when_some(outside, |menu, entry| menu.item(entry));
            let exported = menu_path.clone();
            let menu = menu.when(is_listed, |menu| {
                menu.item(entry(&entity, move |view, window, cx| {
                    view.export_listed(&exported, window, cx)
                }))
            });
            menu.item(
                PopupMenuItem::new(t!("file_menu.history"))
                    .disabled(!has_history)
                    .on_click(move |_, _, cx: &mut App| {
                        let _ = entity.update(cx, |view, cx| view.open_history(&history_path, cx));
                    }),
            )
            .item(
                PopupMenuItem::new(t!("file_menu.blame"))
                    .disabled(!has_history)
                    .on_click(move |_, window, cx: &mut App| {
                        let _ = blame_entity
                            .update(cx, |view, cx| view.open_blame(&blame_path, window, cx));
                    }),
            )
            .item(PopupMenuItem::new(t!("file_menu.copy_path")).on_click(
                move |_, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                },
            ))
            .when(area.is_some() && may_edit, |menu| {
                menu.item(PopupMenuItem::new(t!("edit.edit")).on_click(
                    move |_, window, cx: &mut App| {
                        let _ = edit_entity
                            .update(cx, |view, cx| view.edit_file(&edit_path, window, cx));
                    },
                ))
            })
            .map(|menu| open_entries(menu, &root, &menu_path, cx))
        })
        .into_any_element()
}

/// Says that Git LFS keeps a file.
pub(super) fn lfs_mark(id: ElementId, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .flex_none()
        .px(zoomed(7.))
        .rounded_full()
        .bg(cx.theme().primary.opacity(0.18))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child("LFS")
}

/// Entries opening the file as it is on disk, for the applications found on this computer.
fn open_entries(menu: PopupMenu, root: &Path, path: &str, cx: &App) -> PopupMenu {
    let editor = current_app(AppKind::Editor, cx);
    let terminal = current_app(AppKind::Terminal, cx);
    if editor.is_none() && terminal.is_none() {
        return menu;
    }
    let (file, folder) = (working_file(root, path), containing_folder(root, path));
    menu.separator()
        .when_some(editor, |menu, editor| {
            menu.item(
                PopupMenuItem::new(t!("file_menu.open_in", name = editor.name))
                    .disabled(file.is_none())
                    .on_click(move |_, _, cx: &mut App| {
                        if let Some(file) = &file {
                            editor.open(file, cx);
                        }
                    }),
            )
        })
        .when_some(terminal, |menu, terminal| {
            menu.item(
                PopupMenuItem::new(t!("file_menu.open_folder_in", name = terminal.name))
                    .on_click(move |_, _, cx: &mut App| terminal.open(&folder, cx)),
            )
        })
}
