mod common;

use std::path::Path;

use common::{git, menu_items, open_demo};
use fluxio_app::ui::actions::install_menus;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext};

fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, keys: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(keys, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Clicks the menu entry named `label` of the context menu opened on `target`.
fn choose(cx: &mut TestAppContext, handle: AnyWindowHandle, target: &str, label: &str) {
    let target: gpui_kit::ElementId = target.to_owned().into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(target, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label(label).bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Entries listed, by their index in the reflog, as shown.
fn listed(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Vec<(usize, String)> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        (0..40usize)
            .filter_map(|i| {
                let row = window.try_find(("reflog-entry", i))?;
                Some((i, row.label()?.to_owned()))
            })
            .collect()
    })
    .unwrap()
}

fn label_of(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> Option<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|element| element.label().map(str::to_owned))
    })
    .unwrap()
}

/// A commit made, then left by a reset: only the reflog still knows it.
fn lose_a_commit(cx: &mut TestAppContext, demo: &Path, view: &Entity<RepoView>) -> String {
    git(demo, &["commit", "-q", "--allow-empty", "-m", "Lost work"]);
    let lost = git(demo, &["rev-parse", "HEAD"]);
    git(demo, &["reset", "-q", "--soft", "HEAD~1"]);
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    lost
}

#[gpui_kit::test]
fn the_shortcut_opens_heads_reflog_and_escape_closes_it(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update(|cx| {
        install_menus(cx);
        let items = menu_items(cx, "Repository");
        assert!(items.contains(&"Git Reflog".to_owned()), "{items:?}");
    });
    press(cx, handle, "secondary-y");
    cx.update(|cx| {
        let panel = view.read(cx).reflog().expect("open");
        assert_eq!(panel.name(), "HEAD");
        assert!(!panel.entries().unwrap().is_empty());
    });
    let shown = listed(cx, handle);
    assert_eq!(shown[0].0, 0);
    assert_eq!(shown[0].1, "reset to HEAD", "{shown:?}");
    assert!(label_of(cx, handle, "reflog-footer").is_some());
    press(cx, handle, "escape");
    cx.update(|cx| assert!(view.read(cx).reflog().is_none()));
    press(cx, handle, "secondary-y");
    press(cx, handle, "secondary-y");
    cx.update(|cx| assert!(view.read(cx).reflog().is_none()));
}

#[gpui_kit::test]
fn choosing_an_entry_selects_its_commit_in_the_graph(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    press(cx, handle, "secondary-y");
    let (index, _) = listed(cx, handle)[1].clone();
    click(cx, handle, ("reflog-entry", index));
    let wanted = cx.update(|cx| {
        view.read(cx).reflog().unwrap().entries().unwrap()[index]
            .new
            .clone()
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.reflog().unwrap().current(), Some(index));
        let row = view.selected_row().unwrap();
        assert_eq!(view.snapshot().unwrap().commits[row].id, wanted);
    });
    assert!(label_of(cx, handle, "reflog-commit").is_none());
    let _ = demo;
}

#[gpui_kit::test]
fn a_commit_off_the_branches_is_marked_and_shown_under_the_list(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    let lost = lose_a_commit(cx, &demo, &view);
    press(cx, handle, "secondary-y");
    let shown = listed(cx, handle);
    assert!(shown[0].1.starts_with("reset to HEAD~1"), "{shown:?}");
    assert_eq!(shown[1].1, "commit Lost work");
    cx.update(|cx| {
        let panel = view.read(cx);
        let panel = panel.reflog().unwrap();
        assert!(panel.is_lost(&fluxio_core::CommitId::new(lost.clone())));
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("reflog-lost", 1usize)).is_some());
        assert!(window.try_find(("reflog-lost", 0usize)).is_none());
    })
    .unwrap();
    click(cx, handle, ("reflog-entry", 1usize));
    assert_eq!(
        label_of(cx, handle, "reflog-commit-summary").as_deref(),
        Some("Lost work")
    );
    assert_eq!(
        label_of(cx, handle, "reflog-banner").as_deref(),
        Some("This commit is on no branch. git removes it after 30 days.")
    );
    click(cx, handle, "reflog-only-lost");
    let shown = listed(cx, handle);
    assert_eq!(shown, [(1, "commit Lost work".to_owned())]);
}

#[gpui_kit::test]
fn the_files_of_a_lost_commit_open_their_diff(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    git(&demo, &["stash", "--include-untracked"]);
    std::fs::write(demo.join("lost.txt"), "lost\n").unwrap();
    git(&demo, &["add", "lost.txt"]);
    git(&demo, &["commit", "-q", "-m", "Lost file"]);
    git(&demo, &["reset", "-q", "--hard", "HEAD~1"]);
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    press(cx, handle, "secondary-y");
    let index = listed(cx, handle)
        .into_iter()
        .find(|(_, label)| label == "commit Lost file")
        .unwrap()
        .0;
    click(cx, handle, ("reflog-entry", index));
    click(cx, handle, ("reflog-file", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), Some("lost.txt")));
}

#[gpui_kit::test]
fn the_branch_menu_opens_the_branchs_reflog(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    choose(cx, handle, "ref:main", "Reflog of main");
    cx.update(|cx| {
        let panel = view.read(cx);
        let panel = panel.reflog().expect("open");
        assert_eq!(panel.name(), "main");
        let first = &panel.entries().unwrap()[0];
        assert_eq!(first.selector, "main@{0}");
    });
    // The menu of the header reads another one in the same panel.
    cx.update(|cx| view.update(cx, |view, cx| view.show_reflog_of("gh-pages", cx)));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).reflog().unwrap().name(), "gh-pages"));
    click(cx, handle, "reflog-close");
    cx.update(|cx| assert!(view.read(cx).reflog().is_none()));
}

#[gpui_kit::test]
fn a_rebase_is_folded_into_one_line(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    git(&demo, &["stash", "--include-untracked"]);
    git(&demo, &["switch", "-q", "-c", "rebased", "feature/report"]);
    git(&demo, &["rebase", "-q", "main"]);
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    press(cx, handle, "secondary-y");
    let group = cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window
            .find(("reflog-group", 0usize))
            .label()
            .unwrap()
            .to_owned()
    });
    let group = group.unwrap();
    assert!(group.starts_with("rebase rebased onto main, "), "{group}");
    assert!(
        listed(cx, handle)
            .iter()
            .all(|(index, _)| *index == 0 || *index > 2)
    );
    click(cx, handle, ("reflog-chevron", 0usize));
    let inner: Vec<usize> = listed(cx, handle).into_iter().map(|(i, _)| i).collect();
    assert!(inner.starts_with(&[0, 1, 2]), "{inner:?}");
}

#[gpui_kit::test]
fn the_search_keeps_matching_entries(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    lose_a_commit(cx, &demo, &view);
    press(cx, handle, "secondary-y");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("reflog-search", cx);
        window.input("lost wo", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(listed(cx, handle), [(1, "commit Lost work".to_owned())]);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("zzz", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        label_of(cx, handle, "reflog-empty").as_deref(),
        Some("No entry matches")
    );
}
