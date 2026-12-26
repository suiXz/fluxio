mod common;

use common::apps::Computer;
use common::{choose_in_menu, open_repo};
use fluxio_app::host::System;
use fluxio_app::settings::Settings;
use fluxio_app::tool_choice::{change_tool, current_tool};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::settings_window::open_settings;
use fluxio_git::external_tools::ToolKind;
use fluxio_testkit::{git, write_script};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

/// Meld, as git calls it: it shows two files in `seen`, or saves `result` in the third one.
const MELD: &str = r#"
case "$1" in
--help) echo "meld [OPTION...]" ;;
--output=*)
    echo "$1" >> "$PLACE/merges"
    if [ -f "$PLACE/result" ]; then
        sleep 1.1
        cat "$PLACE/result" > "${1#--output=}"
    fi ;;
*) cat "$1" "$2" > "$PLACE/seen" ;;
esac
"#;

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

impl Fixture {
    /// `a.txt` changed and not committed, or in conflict with another branch.
    fn open(cx: &mut TestAppContext, conflict: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Dana"]);
        git(&repo, &["config", "user.email", "dana@example.test"]);
        let write = |text: &str| std::fs::write(repo.join("a.txt"), text).unwrap();
        let commit = |title: &str| {
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", title]);
        };
        write("one\n");
        commit("First");
        if conflict {
            git(&repo, &["switch", "-q", "-c", "other"]);
            write("theirs\n");
            commit("Theirs");
            git(&repo, &["switch", "-q", "main"]);
            write("ours\n");
            commit("Ours");
            let merge = std::process::Command::new("git")
                .args(["merge", "other"])
                .current_dir(&repo)
                .output();
            assert!(!merge.unwrap().status.success());
        } else {
            write("two\n");
        }
        let apps = dir.path().join("Applications");
        Computer::new(cx, System::Linux, &apps, &[]);
        let place = fluxio_testkit::slashed(dir.path());
        write_script(&apps.join("bin/meld"), &MELD.replace("$PLACE", &place));
        let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
        let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
        cx.update(common::with_git);
        cx.update(fluxio_app::git_choice::search_again);
        cx.run_until_parked();
        common::resize(cx, handle, 1400., 900.);
        Self { dir, handle, view }
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    /// What Meld saves the next time.
    fn will_save(&self, text: &str) {
        std::fs::write(self.dir.path().join("result"), text).unwrap();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id);
            found.and_then(|found| found.label().map(str::to_owned))
        })
        .unwrap()
    }

    fn status(&self) -> String {
        let status = git(&self.dir.path().join("repo"), &["status", "--short"]);
        status.trim().to_owned()
    }

    fn show_file(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.select_working(cx)));
        cx.run_until_parked();
        self.click(cx, ("unstaged-file", 0usize));
    }
}

#[gpui_kit::test]
fn the_diff_opens_in_the_tool_chosen_in_settings(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx, false);
    cx.update(open_settings);
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    let settings = windows.into_iter().find(|w| *w != fixture.handle).unwrap();
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        window.click(("settings-page", 4usize), cx);
        window.render_frame(cx);
        assert_eq!(window.find("settings-diff-tool").label(), Some("None"));
        assert_eq!(window.find("settings-merge-tool").label(), Some("None"));
    })
    .unwrap();
    choose_in_menu(cx, settings, "settings-diff-tool", "Meld");
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("settings-diff-tool").label(), Some("Meld"));
        assert_eq!(window.find("settings-merge-tool").label(), Some("None"));
    })
    .unwrap();
    let kept = Settings::load(&fixture.dir.path().join("settings"));
    assert_eq!(kept.diff_tool.as_deref(), Some("meld"));
    assert_eq!(kept.merge_tool, None);

    fixture.show_file(cx);
    choose_in_menu(cx, fixture.handle, "diff-display", "Open in Meld");
    cx.run_until_parked();
    assert_eq!(fixture.read("seen"), "one\ntwo\n");
    assert_eq!(fixture.status(), "M a.txt");
}

#[gpui_kit::test]
fn the_display_menu_leads_to_the_choice_of_a_tool(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx, false);
    fixture.show_file(cx);
    choose_in_menu(cx, fixture.handle, "diff-display", "Choose a Diff Tool…");
    assert_eq!(cx.update(|cx| cx.windows()).len(), 2);
}

#[gpui_kit::test]
fn the_tool_of_git_is_used_until_another_choice(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx, false);
    let script = fixture.dir.path().join("bin/git");
    write_script(
        &script,
        "case \"$*\" in *--get-regexp*tool*) printf 'merge.tool\\nkdiff3\\0' ;; *) exec git \"$@\" ;; esac",
    );
    cx.update(|cx| {
        cx.set_global(fluxio_app::git_choice::GitSearch {
            find: std::sync::Arc::new(move |_| fluxio_git::programs::GitPrograms {
                programs: vec![fluxio_git::programs::GitProgram {
                    path: script.clone(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: std::sync::Arc::new(|_| None),
        });
        fluxio_app::git_choice::search_again(cx);
    });
    cx.run_until_parked();
    let tool = |cx: &mut TestAppContext, kind| {
        let tool = cx.update(|cx| current_tool(kind, cx));
        tool.map(|tool| (tool.key, tool.program))
    };
    let named = Some(("kdiff3".to_owned(), None));
    assert_eq!(tool(cx, ToolKind::Diff), named);
    assert_eq!(tool(cx, ToolKind::Merge), named);
    cx.update(|cx| change_tool(ToolKind::Diff, "", cx));
    assert_eq!(tool(cx, ToolKind::Diff), None);
    assert_eq!(tool(cx, ToolKind::Merge), named);
}

#[gpui_kit::test]
fn a_conflict_resolved_in_the_tool_is_staged(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx, true);
    cx.update(|cx| change_tool(ToolKind::Merge, "meld", cx));
    let open = fixture.label(cx, "operation-merge-tool");
    assert_eq!(open.as_deref(), Some("Open in Meld"));

    // Closed without saving.
    fixture.click(cx, "operation-merge-tool");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("a.txt is still in conflict"));
    assert_eq!(fixture.status(), "UU a.txt");

    // Marks are left.
    fixture.will_save("<<<<<<< ours\nours\n=======\ntheirs\n>>>>>>> other\nmore\n");
    fixture.click(cx, ("notification-reopen", 0usize));
    let title = fixture.label(cx, ("notification-title", 1usize));
    assert_eq!(title.as_deref(), Some("a.txt is still in conflict"));
    assert_eq!(fixture.status(), "UU a.txt");

    fixture.will_save("both\n");
    fixture.click(cx, ("notification-reopen", 1usize));
    let title = fixture.label(cx, ("notification-title", 2usize));
    assert_eq!(title.as_deref(), Some("a.txt is resolved"));
    assert_eq!(fixture.status(), "M  a.txt");
    assert_eq!(fixture.read("merges").lines().count(), 3);
    assert_eq!(fixture.label(cx, "operation-merge-tool"), None);
}
