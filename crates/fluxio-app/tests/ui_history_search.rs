mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{git, leave_old_files, open_repo, with_git};
use fluxio_app::model::search::SearchMode;
use fluxio_app::ui::history_search::SearchProgress;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Context, Entity, TestAppContext, Window};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn commit(root: &Path, files: &[(&str, &str)], message: &str, author: &str, date: &str) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git(root, &["add", "-A"]);
    let author = format!("{author} <{author}@example.test>");
    let args = [
        "commit", "-q", "-m", message, "--author", &author, "--date", date,
    ];
    git(root, &args);
}

/// `main` with four commits, and `side` with one more.
fn make(root: &Path) {
    git(root, &["init", "-q", "-b", "main"]);
    let many: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let form = format!("check_email\n{many}check_email\n");
    commit(
        root,
        &[("a.txt", "a\n"), ("src/login/form.rs", &form)],
        "Form",
        "Leo",
        "2026-01-10T12:00:00Z",
    );
    commit(
        root,
        &[("a.txt", "b\n")],
        "Notes\n\nKeeps the filter visible.",
        "Ada",
        "2026-02-10T12:00:00Z",
    );
    let form = format!("none\n{many}none\n");
    commit(
        root,
        &[("a.txt", "c\n"), ("src/login/form.rs", &form)],
        "Without the check",
        "Ada",
        "2026-03-10T12:00:00Z",
    );
    git(root, &["checkout", "-q", "-b", "side"]);
    commit(
        root,
        &[("side.txt", "check_email\n")],
        "Aside",
        "Leo",
        "2026-03-11T12:00:00Z",
    );
    git(root, &["checkout", "-q", "main"]);
    commit(
        root,
        &[("b.txt", "b\n")],
        "Last",
        "Leo",
        "2026-04-10T12:00:00Z",
    );
}

fn open(cx: &mut TestAppContext, prepare: impl Fn(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir(&root).unwrap();
    make(&root);
    prepare(&root);
    let reader = Arc::new(GixRepository::open(&root).unwrap());
    let (handle, view) = open_repo(cx, reader, &root, &dir.path().join("settings"));
    cx.update(with_git);
    Fixture {
        _dir: dir,
        root,
        handle,
        view,
    }
}

impl Fixture {
    fn act(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut RepoView, &mut Window, &mut Context<RepoView>),
    ) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| act(view, window, cx))
        })
        .unwrap();
        self.settle(cx);
    }

    fn settle(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        self.settle(cx);
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(text, cx);
        })
        .unwrap();
        self.settle(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        self.settle(cx);
    }

    /// Opens the search in a mode, then types and confirms.
    fn ask(&self, cx: &mut TestAppContext, mode: &'static str, text: &str) {
        self.press(cx, "secondary-f");
        self.click(cx, mode);
        self.type_text(cx, text);
        self.press(cx, "enter");
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id);
            found.map(|found| found.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn count(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, "search-count").unwrap()
    }

    fn found(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let rows = view.search().unwrap().matches.iter();
            let commits = &view.snapshot().unwrap().commits;
            rows.map(|row| commits[*row].summary.clone()).collect()
        })
    }

    fn selected(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let row = view.selected_row().unwrap();
            view.snapshot().unwrap().commits[row].summary.clone()
        })
    }
}

#[gpui_kit::test]
fn a_content_is_searched_with_enter(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-f");
    f.click(cx, "search-mode-content");
    f.type_text(cx, "check_email");
    assert_eq!(f.count(cx), "↵ to search");
    assert!(f.found(cx).is_empty());
    f.press(cx, "enter");
    assert_eq!(f.count(cx), "1/3");
    let mut found = f.found(cx);
    found.sort();
    assert_eq!(found, ["Aside", "Form", "Without the check"]);
    // ↵ again goes to the next one.
    let first = f.selected(cx);
    f.press(cx, "enter");
    assert_eq!(f.count(cx), "2/3");
    assert_ne!(f.selected(cx), first);
}

#[gpui_kit::test]
fn a_content_is_searched_after_a_pause_in_the_typing(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let pause = |cx: &mut TestAppContext, millis: u64| {
        cx.executor().advance_clock(Duration::from_millis(millis));
        f.settle(cx);
    };
    f.press(cx, "secondary-f");
    f.click(cx, "search-mode-content");
    f.type_text(cx, "check");
    pause(cx, 300);
    // Each letter starts the pause again.
    f.type_text(cx, "_email");
    pause(cx, 300);
    assert_eq!(f.count(cx), "↵ to search");
    pause(cx, 300);
    assert_eq!(f.count(cx), "1/3");
    // Another mode searches the same text by itself.
    f.click(cx, "search-mode-file");
    assert_eq!(f.count(cx), "↵ to search");
    pause(cx, 800);
    assert_eq!(f.count(cx), "0 results");
    // A single letter is too little to start alone.
    f.press(cx, "secondary-f");
    f.type_text(cx, "a");
    pause(cx, 2_000);
    assert_eq!(f.count(cx), "↵ to search");
    // Closing the bar forgets the search to come.
    f.type_text(cx, ".txt");
    f.press(cx, "escape");
    pause(cx, 800);
    assert!(cx.update(|cx| f.view.read(cx).search().is_none()));
}

#[gpui_kit::test]
fn the_files_found_come_first_and_open_where_the_text_is(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "search-mode-content", "check_email");
    let row = cx.update(|cx| {
        let commits = &f.view.read(cx).snapshot().unwrap().commits;
        commits
            .iter()
            .position(|c| c.summary == "Without the check")
            .unwrap()
    });
    f.act(cx, |view, _, cx| view.select_row(row, cx));
    let file = |i: usize| gpui_kit::ElementId::from(("detail-file", i));
    assert_eq!(f.label(cx, file(0)).as_deref(), Some("src/login/form.rs"));
    assert_eq!(f.label(cx, file(1)).as_deref(), Some("a.txt"));
    assert_eq!(
        f.label(cx, ("detail-found", 0usize)).as_deref(),
        Some("found")
    );
    assert_eq!(f.label(cx, ("detail-found", 1usize)), None);

    f.act(cx, |view, window, cx| {
        view.open_diff("src/login/form.rs".to_owned(), window, cx)
    });
    assert_eq!(f.label(cx, "diff-find").as_deref(), Some("found 1/2"));
    f.click(cx, "diff-next-hunk");
    assert_eq!(f.label(cx, "diff-find").as_deref(), Some("found 2/2"));
    f.click(cx, "diff-next-hunk");
    assert_eq!(f.label(cx, "diff-find").as_deref(), Some("found 2/2"));
    f.act(cx, |view, _, cx| {
        view.set_diff_layout(fluxio_app::settings::DiffLayout::Split, cx);
        view.step_hunk(-1, cx);
    });
    assert_eq!(f.label(cx, "diff-find").as_deref(), Some("found 1/2"));
    // The other file has its usual hunks.
    f.act(cx, |view, window, cx| {
        view.open_diff("a.txt".to_owned(), window, cx)
    });
    assert_eq!(f.label(cx, "diff-find"), None);
    // Esc closes the diff first, then the search.
    f.press(cx, "escape");
    cx.update(|cx| {
        assert_eq!(f.view.read(cx).diff_path(), None);
        assert!(f.view.read(cx).search().is_some());
    });
    f.press(cx, "escape");
    cx.update(|cx| assert!(f.view.read(cx).search().is_none()));
}

#[gpui_kit::test]
fn a_content_not_found_offers_to_ignore_the_case(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "search-mode-content", "Check_Email");
    assert_eq!(f.count(cx), "0 results");
    let note = f.label(cx, "search-case-note");
    assert_eq!(note.as_deref(), Some("Case matters in Content mode."));
    f.click(cx, "search-case-off");
    assert_eq!(f.count(cx), "1/3");
    assert_eq!(f.label(cx, "search-case-note"), None);
    // A click on « Aa » searches again too.
    f.click(cx, "search-case");
    assert_eq!(f.count(cx), "0 results");
}

#[gpui_kit::test]
fn a_file_or_a_folder_is_searched(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "search-mode-file", "form.rs");
    assert_eq!(f.found(cx), ["Without the check", "Form"]);
    // A part of the name is enough.
    f.ask(cx, "search-mode-file", "orm.r");
    assert_eq!(f.found(cx), ["Without the check", "Form"]);
    f.act(cx, |view, window, cx| {
        view.set_search_mode(SearchMode::Message, window, cx)
    });
    assert_eq!(f.count(cx), "0 results");
    f.act(cx, |view, window, cx| {
        view.set_search_mode(SearchMode::File, window, cx)
    });
    assert_eq!(f.count(cx), "↵ to search");
    // The text of a file search is no filter.
    assert_eq!(f.label(cx, "search-filters").as_deref(), Some("Filters"));
}

#[gpui_kit::test]
fn the_description_is_searched_at_each_letter(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-f");
    f.type_text(cx, "FILTER visible");
    assert_eq!(f.found(cx), ["Notes"]);
    assert_eq!(f.count(cx), "1/1");
    assert_eq!(f.selected(cx), "Notes");
}

#[gpui_kit::test]
fn filters_add_up(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-f");
    f.click(cx, "search-filters");
    f.act(cx, |view, _, cx| {
        view.set_search_author(Some("Leo".to_owned()), cx)
    });
    assert_eq!(f.found(cx).len(), 3);
    assert_eq!(
        f.label(cx, "search-filters").as_deref(),
        Some("Filters · 1")
    );
    f.click(cx, "search-branch");
    assert_eq!(f.found(cx), ["Last", "Form"]);
    f.click(cx, "search-until");
    f.type_text(cx, "2026-0");
    assert_eq!(
        f.label(cx, "search-until-field").as_deref(),
        Some("This date cannot be read")
    );
    assert_eq!(f.found(cx), ["Last", "Form"]);
    f.type_text(cx, "3");
    assert_eq!(f.found(cx), ["Form"]);
    assert_eq!(
        f.label(cx, "search-filters").as_deref(),
        Some("Filters · 3")
    );
    // A file needs git, so ↵.
    f.click(cx, "search-path");
    f.type_text(cx, "a.txt");
    assert_eq!(f.count(cx), "↵ to search");
    f.press(cx, "enter");
    assert_eq!(f.found(cx), ["Form"]);
    // Closing the line of filters keeps them; opening it again shows the author.
    f.click(cx, "search-filters");
    f.click(cx, "search-filters");
    assert_eq!(
        f.label(cx, "search-filters").as_deref(),
        Some("Filters · 4")
    );
}

#[gpui_kit::test]
fn a_text_and_a_file_are_searched_together(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-f");
    f.type_text(cx, "filter");
    f.click(cx, "search-filters");
    f.click(cx, "search-path");
    f.type_text(cx, "a.txt");
    f.press(cx, "enter");
    assert_eq!(f.found(cx), ["Notes"]);
    f.type_text(cx, "x");
    f.press(cx, "enter");
    assert!(f.found(cx).is_empty());
}

#[gpui_kit::test]
fn results_of_hidden_branches_are_counted(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.act(cx, |view, _, cx| view.hide_ref("side", cx));
    f.ask(cx, "search-mode-content", "check_email");
    assert_eq!(f.count(cx), "1/2");
    let note = f.label(cx, "search-hidden");
    assert_eq!(note.as_deref(), Some("and 1 in a hidden branch"));
    f.click(cx, "search-show-hidden");
    // The one shown stays the one shown, below the commit of the branch.
    assert_eq!(f.count(cx), "2/3");
    assert_eq!(f.label(cx, "search-hidden"), None);
}

#[gpui_kit::test]
fn a_commit_that_comes_later_is_searched_too(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "search-mode-file", "b.txt");
    assert_eq!(f.found(cx), ["Last"]);
    let date = "2026-05-10T12:00:00Z";
    commit(&f.root, &[("b.txt", "c\n")], "Newest", "Leo", date);
    commit(&f.root, &[("c.txt", "c\n")], "Other", "Leo", date);
    f.act(cx, |view, _, cx| view.reload(cx));
    assert_eq!(f.found(cx), ["Newest", "Last"]);
    // The one shown stays the one shown.
    assert_eq!(f.count(cx), "2/2");
    f.click(cx, "search-filters");
    f.click(cx, "search-branch");
    git(&f.root, &["checkout", "-q", "side"]);
    f.act(cx, |view, _, cx| view.reload(cx));
    assert!(f.found(cx).is_empty());
}

#[gpui_kit::test]
fn a_search_can_be_stopped(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-f");
    f.click(cx, "search-mode-content");
    f.type_text(cx, "check_email");
    let progress = |cx: &mut TestAppContext| {
        cx.update(|cx| f.view.read(cx).search_progress().cloned().unwrap())
    };
    cx.update_window(f.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    // Seen before the background work has begun.
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        let status = window.find("search-status").label().map(str::to_owned);
        assert_eq!(status.as_deref(), Some("0 found, searching…"));
        assert_eq!(window.find("search-count").label(), Some("…"));
        assert!(window.try_find("search-progress").is_some());
        window.click("search-stop", cx);
    })
    .unwrap();
    f.settle(cx);
    assert_eq!(progress(cx), SearchProgress::Stopped(None));
    let status = f.label(cx, "search-status");
    assert_eq!(status.as_deref(), Some("0 found, search stopped"));
    // Nothing to stop any more.
    f.act(cx, |view, _, cx| view.stop_search(cx));
    assert!(f.found(cx).is_empty());
}

#[gpui_kit::test]
fn the_last_search_is_offered_again(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "search-mode-content", "check_email");
    f.press(cx, "escape");
    f.press(cx, "secondary-f");
    assert_eq!(f.count(cx), "↵ to search");
    f.press(cx, "enter");
    assert_eq!(f.count(cx), "1/3");
    // The whole text is selected: typing replaces it.
    f.press(cx, "secondary-f");
    f.type_text(cx, "nowhere");
    f.press(cx, "enter");
    assert_eq!(f.count(cx), "0 results");
}

#[gpui_kit::test]
fn old_files_left_on_the_server_come_only_once_asked_for(cx: &mut TestAppContext) {
    let f = open(cx, |root| drop(leave_old_files(root)));
    f.ask(cx, "search-mode-content", "check_email");
    let progress = |cx: &mut TestAppContext| {
        cx.update(|cx| f.view.read(cx).search_progress().cloned().unwrap())
    };
    assert_eq!(progress(cx), SearchProgress::PartialClone);
    let status = f.label(cx, "search-status").unwrap();
    assert!(status.contains("still on the server"), "{status}");
    // The name of a file asks for nothing.
    f.act(cx, |view, window, cx| {
        view.search_for("x", window, cx);
        view.set_search_mode(SearchMode::File, window, cx);
    });
    f.press(cx, "secondary-f");
    f.type_text(cx, "form.rs");
    f.press(cx, "enter");
    assert_eq!(f.found(cx).len(), 2);

    f.ask(cx, "search-mode-content", "check_email");
    f.click(cx, "search-receive");
    assert_eq!(progress(cx), SearchProgress::Done);
    assert_eq!(f.found(cx).len(), 3);
}

#[gpui_kit::test]
fn a_search_says_why_the_old_files_do_not_come(cx: &mut TestAppContext) {
    let f = open(cx, |root| {
        let server = leave_old_files(root);
        std::fs::rename(&server, server.with_file_name("gone")).unwrap();
    });
    f.ask(cx, "search-mode-content", "check_email");
    f.click(cx, "search-receive");
    let status = f.label(cx, "search-status").unwrap();
    assert!(status.contains("does not appear to be a git"), "{status}");
}

#[gpui_kit::test]
fn without_git_the_search_says_so(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    cx.update(common::without_git);
    f.ask(cx, "search-mode-file", "form.rs");
    let status = f.label(cx, "search-status").unwrap();
    assert!(status.starts_with("The search failed: No git"), "{status}");
}
