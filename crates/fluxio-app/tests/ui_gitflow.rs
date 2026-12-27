mod common;

use std::path::PathBuf;

use common::{choose_in_menu, git, menu_items, open_demo, with_git};
use fluxio_app::ui::actions::install_menus;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::FlowKind;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    git(&demo, &["config", "user.name", "Dana"]);
    git(&demo, &["config", "user.email", "dana@example.test"]);
    cx.update(with_git);
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    /// Runs git in the repository, then reads it again.
    fn git(&self, cx: &mut TestAppContext, args: &[&str]) {
        git(&self.demo, args);
        self.view.update(cx, |view, cx| view.reload(cx));
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> String {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .unwrap()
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

    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        let select_all = "secondary-a";
        self.click(cx, field);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(select_all, cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn prepare(&self, cx: &mut TestAppContext) {
        self.ask(cx);
        self.click(cx, "prompt-confirm");
    }

    /// Opens the window that prepares GitFlow, or that changes its settings.
    fn ask(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| view.ask_flow(window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn start(&self, cx: &mut TestAppContext, kind: FlowKind, name: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.ask_start_flow(kind, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        self.type_in(cx, "flow-start-name", name);
    }

    /// Ready to finish `branch`, on top of `develop` and with a commit of its own.
    fn branch_to_finish(&self, cx: &mut TestAppContext, branch: &str) {
        self.git(cx, &["branch", "develop", "main"]);
        self.git(cx, &["switch", "-q", "-c", branch, "develop"]);
        self.write_commit(cx, "version.txt", "1.1\n");
        self.prepare(cx);
        self.finish(cx, branch);
    }

    fn write_commit(&self, cx: &mut TestAppContext, file: &str, text: &str) {
        std::fs::write(self.demo.join(file), text).unwrap();
        git(&self.demo, &["add", file]);
        self.git(cx, &["commit", "-q", "-m", &format!("write {file}")]);
    }

    fn finish(&self, cx: &mut TestAppContext, branch: &str) {
        self.click(cx, ElementId::Name(format!("finish:{branch}").into()));
    }

    fn steps(&self, cx: &mut TestAppContext) -> Vec<String> {
        let mut steps = Vec::new();
        while self.shows(cx, ("flow-step", steps.len())) {
            steps.push(self.label(cx, ("flow-step", steps.len())));
        }
        steps
    }

    /// Every title on screen, the last one first.
    fn last_title(&self, cx: &mut TestAppContext) -> String {
        let shown: Vec<usize> = (0..9)
            .filter(|i| self.shows(cx, ("notification-title", *i)))
            .collect();
        self.label(cx, ("notification-title", *shown.last().unwrap()))
    }

    fn refs(&self) -> String {
        git(&self.demo, &["show-ref", "--heads", "--tags"])
    }

    fn head(&self) -> String {
        git(&self.demo, &["branch", "--show-current"]).trim().into()
    }

    fn tip(&self, name: &str) -> String {
        git(&self.demo, &["rev-parse", name]).trim().into()
    }
}

#[gpui_kit::test]
fn gitflow_takes_no_room_until_it_is_prepared(cx: &mut TestAppContext) {
    let f = open(cx);
    assert!(!f.shows(cx, "section:GitFlow"));
    cx.update(install_menus);
    let items = cx.update(|cx| menu_items(cx, "Repository"));
    assert!(items.contains(&"Set Up GitFlow…".to_owned()), "{items:?}");
}

#[gpui_kit::test]
fn preparing_creates_develop_and_shows_the_section(cx: &mut TestAppContext) {
    let f = open(cx);
    let (head, main) = (f.head(), f.tip("main"));
    f.ask(cx);
    let text = f.label(cx, "prompt-text");
    assert!(text.contains("develop will be created from main"), "{text}");
    f.click(cx, "prompt-confirm");
    assert_eq!(
        f.label(cx, ("notification-title", 0usize)),
        "GitFlow is ready"
    );
    assert_eq!((f.head(), f.tip("develop")), (head, main));
    let prefix = git(&f.demo, &["config", "--local", "gitflow.prefix.feature"]);
    assert_eq!(prefix.trim(), "feature/");
    assert!(f.shows(cx, "section:GitFlow") && !f.shows(cx, "folder:Local:feature"));
    assert_eq!(f.label(cx, "flow-group:release"), "Releases, None");
    assert_eq!(f.label(cx, "flow-group:feature"), "Features");
}

#[gpui_kit::test]
fn names_that_cannot_work_are_refused(cx: &mut TestAppContext) {
    let f = open(cx);
    f.ask(cx);
    for (field, typed, error) in [
        ("flow-main", "nowhere", "There is no branch named nowhere"),
        ("flow-main", "main", ""),
        ("flow-develop", "main", "need different names"),
        ("flow-develop", "develop", ""),
        ("flow-release", "feature/", "need different prefixes"),
        ("flow-release", "a..b/", "does not accept this name"),
    ] {
        f.type_in(cx, field, typed);
        match error {
            "" => assert!(!f.shows(cx, "flow-error"), "{field} {typed}"),
            _ => {
                let shown = f.label(cx, "flow-error");
                assert!(shown.contains(error), "{shown}");
            }
        }
    }
    f.click(cx, "prompt-confirm");
    assert!(git(&f.demo, &["branch", "--list", "develop"]).is_empty());
}

#[gpui_kit::test]
fn a_feature_starts_from_develop(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop", "main~1"]);
    f.prepare(cx);
    let from = f.tip("develop");
    f.start(cx, FlowKind::Feature, "export-pdf");
    assert_eq!(
        f.label(cx, "prompt-text"),
        "Creates feature/export-pdf from develop, and checks it out."
    );
    f.click(cx, "prompt-confirm");
    assert_eq!(
        (f.head(), f.tip("HEAD")),
        ("feature/export-pdf".to_owned(), from)
    );
    assert!(f.shows(cx, "ref:feature/export-pdf"));
    assert_eq!(
        f.label(cx, ("notification-title", 1usize)),
        "Feature started"
    );
}

#[gpui_kit::test]
fn a_hotfix_starts_from_main(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop", "main~1"]);
    f.prepare(cx);
    choose_in_menu(cx, f.handle, "flow-start", "Hotfix… (from main)");
    f.type_in(cx, "flow-start-name", "1.0.1");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.head(), "hotfix/1.0.1");
    assert_eq!(f.tip("HEAD"), f.tip("main"));
}

#[gpui_kit::test]
fn a_name_that_is_taken_is_not_started(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "release/1.0"]);
    f.prepare(cx);
    let head = f.head();
    f.start(cx, FlowKind::Release, "1.0");
    let error = f.label(cx, "flow-error");
    assert!(error.contains("release/1.0"), "{error}");
    f.click(cx, "prompt-confirm");
    assert_eq!(f.head(), head);
}

#[gpui_kit::test]
fn settings_of_another_tool_are_left_alone(cx: &mut TestAppContext) {
    let f = open(cx);
    f.git(cx, &["branch", "develop"]);
    for (key, value) in [
        ("gitflow.version", "1.0"),
        ("gitflow.branch.main.type", "base"),
        ("gitflow.branch.develop.type", "base"),
        ("gitflow.branch.develop.parent", "main"),
    ] {
        f.git(cx, &["config", "--local", key, value]);
    }
    f.ask(cx);
    assert!(!f.shows(cx, "flow-main"));
}

#[gpui_kit::test]
fn a_release_is_finished_and_undone(cx: &mut TestAppContext) {
    let f = open(cx);
    f.branch_to_finish(cx, "release/1.1");
    let before = f.refs();
    assert_eq!(f.label(cx, "prompt-title"), "Finish release 1.1");
    assert_eq!(
        f.steps(cx),
        [
            "Merge release/1.1 into main, no conflict",
            "Tag v1.1 on main",
            "Merge tag v1.1 into develop, no conflict",
            "Delete release/1.1",
        ]
    );
    f.click(cx, "prompt-confirm");
    assert_eq!(f.last_title(cx), "Release 1.1 finished");
    assert_eq!(f.head(), "develop");
    assert_eq!(f.tip("v1.1^{commit}"), f.tip("main"));
    let message = git(&f.demo, &["tag", "-l", "--format=%(contents)", "v1.1"]);
    assert_eq!(message.trim(), "Version 1.1");
    cx.update_window(f.handle, |_, _, cx| {
        f.view.update(cx, |view, cx| view.undo_last(cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.last_title(cx), "Finish undone");
    assert_eq!((f.refs(), f.head()), (before, "release/1.1".to_owned()));
}

#[gpui_kit::test]
fn a_feature_is_finished_in_one_commit_and_kept(cx: &mut TestAppContext) {
    let f = open(cx);
    f.branch_to_finish(cx, "feature/pdf");
    f.click(cx, "flow-squash");
    f.click(cx, "flow-keep");
    assert_eq!(
        f.steps(cx),
        ["One commit of feature/pdf on develop, no conflict"]
    );
    f.click(cx, "prompt-confirm");
    assert_eq!(f.last_title(cx), "Feature pdf finished");
    let last = git(&f.demo, &["log", "-1", "--format=%s|%P", "develop"]);
    assert_eq!(last.trim(), format!("write version.txt|{}", f.tip("main")));
    assert!(f.shows(cx, "ref:feature/pdf"));
}

#[gpui_kit::test]
fn a_conflict_is_foreseen_then_told_by_the_banner(cx: &mut TestAppContext) {
    let f = open(cx);
    f.branch_to_finish(cx, "release/1.1");
    f.click(cx, "prompt-cancel");
    f.git(cx, &["switch", "-q", "develop"]);
    f.write_commit(cx, "version.txt", "2.0\n");
    let before = f.refs();
    f.finish(cx, "release/1.1");
    let foreseen = f.steps(cx).remove(2);
    assert_eq!(foreseen, "Merge tag v1.1 into develop, 1 file in conflict");
    f.click(cx, "prompt-confirm");
    let text = f.label(cx, "operation-text");
    assert!(
        text.starts_with("Finishing release 1.1, step 3 of 4"),
        "{text}"
    );
    let note = f.label(cx, "operation-note");
    assert_eq!(note, "main is done, with its tag. develop is left.");
    assert!(!f.shows(cx, "operation-skip"));
    f.click(cx, "operation-abort");
    assert_eq!(f.refs(), before);
    assert!(!f.shows(cx, "operation"));
}

#[gpui_kit::test]
fn a_push_refused_leaves_the_choice(cx: &mut TestAppContext) {
    let f = open(cx);
    f.branch_to_finish(cx, "release/1.1");
    let origin = f.demo.parent().unwrap().join("origin.git");
    let away = origin.with_extension("away");
    std::fs::rename(&origin, &away).unwrap();
    f.click(cx, "flow-push");
    assert_eq!(f.steps(cx).last().unwrap(), "Push to origin");
    f.click(cx, "prompt-confirm");
    let text = f.label(cx, "operation-text");
    assert_eq!(
        text,
        "Finishing release 1.1, step 5 of 5: the push has not left"
    );
    f.click(cx, "operation-skip");
    assert_eq!(f.last_title(cx), "Release 1.1 finished");
    assert!(!f.shows(cx, "operation"));
}

#[gpui_kit::test]
fn a_late_branch_is_told_first_and_brought_up_to_date(cx: &mut TestAppContext) {
    let f = open(cx);
    // The server has one more commit on main than here.
    f.git(cx, &["push", "-q", "-u", "origin", "main"]);
    f.git(cx, &["branch", "develop", "main~1"]);
    f.git(cx, &["switch", "-q", "-c", "hotfix/1.0.1", "main~1"]);
    f.git(cx, &["branch", "-f", "main", "main~1"]);
    f.write_commit(cx, "fix.txt", "fixed\n");
    f.prepare(cx);
    f.finish(cx, "hotfix/1.0.1");
    assert_eq!(
        f.label(cx, "flow-late"),
        "main is not up to date: origin/main has 1 more commit."
    );
    f.click(cx, "flow-update");
    assert_eq!(f.tip("main"), f.tip("origin/main"));
    f.finish(cx, "hotfix/1.0.1");
    assert!(!f.shows(cx, "flow-late") && f.shows(cx, "flow-message"));
}

#[gpui_kit::test]
fn changed_files_wait_for_the_end_of_a_branch(cx: &mut TestAppContext) {
    let f = open(cx);
    f.branch_to_finish(cx, "release/1.1");
    f.click(cx, "prompt-cancel");
    std::fs::write(f.demo.join("version.txt"), "changed\n").unwrap();
    f.git(cx, &["status"]);
    f.finish(cx, "release/1.1");
    let error = f.label(cx, "flow-error");
    assert!(error.starts_with("Some files are changed"), "{error}");
}
