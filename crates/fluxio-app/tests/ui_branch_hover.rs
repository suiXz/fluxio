mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, resize};
use fluxio_app::settings::Settings;
use fluxio_app::ui::branch_hover::HOVER_DELAY;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, ScrollDelta, TestAppContext, point, px,
};

const SIDE: &str = "refs/heads/side";

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn commit(repo: &Path, text: &str) {
    git(repo, &["commit", "-q", "--allow-empty", "-m", text]);
}

/// `side` leaves `main`, checked out, after its first commit, and has two of its own.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    commit(&repo, "First");
    git(&repo, &["switch", "-q", "-c", "side"]);
    commit(&repo, "Side one");
    commit(&repo, "Side two");
    git(&repo, &["switch", "-q", "main"]);
    commit(&repo, "Next");
    reopen(cx, dir)
}

fn reopen(cx: &mut TestAppContext, dir: tempfile::TempDir) -> Fixture {
    let repo = dir.path().join("repo");
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    resize(cx, handle, 1400., 900.);
    cx.run_until_parked();
    Fixture { dir, handle, view }
}

impl Fixture {
    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn settings(&self) -> PathBuf {
        self.dir.path().join("settings")
    }

    fn hover(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.hover(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn rest(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(HOVER_DELAY);
        cx.run_until_parked();
    }

    fn row(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        self.view.read_with(cx, |view, _| {
            let commits = &view.snapshot().unwrap().commits;
            commits.iter().position(|c| c.summary == summary).unwrap()
        })
    }

    /// Summaries of the commits that fade.
    fn faded(&self, cx: &mut TestAppContext) -> Vec<String> {
        let faded = self.view.read_with(cx, |view, _| {
            let commits = view.snapshot().unwrap().commits.iter().enumerate();
            let faded = commits.filter(|(row, _)| view.is_faded(*row));
            faded.map(|(_, c)| c.summary.clone()).collect::<Vec<_>>()
        });
        let mut faded = faded;
        faded.sort();
        faded
    }

    fn lane(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        let row = self.row(cx, summary);
        self.view
            .read_with(cx, |view, _| view.snapshot().unwrap().graph.lane(row))
    }

    fn pin(&self, cx: &mut TestAppContext, branch: Option<&str>) {
        let branch = branch.map(str::to_owned);
        cx.update(|cx| self.view.update(cx, |view, cx| view.pin(branch, cx)));
        cx.run_until_parked();
    }

    fn sees(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }
}

#[gpui_kit::test]
fn a_branch_under_the_pointer_fades_the_other_ones(cx: &mut TestAppContext) {
    let f = open(cx);
    f.hover(cx, "ref:side");
    assert!(f.faded(cx).is_empty(), "too early");
    f.rest(cx);
    assert_eq!(f.faded(cx), ["First", "Next"]);

    f.hover(cx, "ref:main");
    assert!(f.faded(cx).is_empty());
    f.rest(cx);
    assert_eq!(f.faded(cx), ["Side one", "Side two"]);

    f.hover(cx, "refs-filter");
    assert!(f.faded(cx).is_empty());
}

#[gpui_kit::test]
fn the_label_of_the_graph_does_the_same_until_the_list_scrolls(cx: &mut TestAppContext) {
    let f = open(cx);
    let row = f.row(cx, "Side two");
    f.hover(cx, ("ref-label", row));
    f.rest(cx);
    assert_eq!(f.faded(cx), ["First", "Next"]);
    cx.update_window(f.handle, |_, window, cx| {
        window.scroll(
            "commit-scroll",
            ScrollDelta::Pixels(point(px(0.), px(-40.))),
            cx,
        )
    })
    .unwrap();
    cx.run_until_parked();
    assert!(f.faded(cx).is_empty());
}

#[gpui_kit::test]
fn passing_by_or_the_setting_turned_off_fades_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    f.hover(cx, "ref:side");
    f.hover(cx, "refs-filter");
    f.rest(cx);
    assert!(f.faded(cx).is_empty());

    let mut settings = Settings::load(&f.settings());
    settings.hover_dims_nothing = true;
    settings.save(&f.settings()).unwrap();
    f.hover(cx, "ref:side");
    f.rest(cx);
    assert!(f.faded(cx).is_empty());
}

#[gpui_kit::test]
fn a_pinned_branch_keeps_the_first_column_and_is_remembered(cx: &mut TestAppContext) {
    let f = open(cx);
    let row = f.row(cx, "Side two");
    assert_eq!((f.lane(cx, "Next"), f.lane(cx, "Side two")), (0, 1));
    assert!(!f.sees(cx, ("label-pin", row)));

    f.pin(cx, Some(SIDE));
    assert_eq!((f.lane(cx, "Next"), f.lane(cx, "Side two")), (1, 0));
    assert!(f.sees(cx, ("label-pin", row)));

    let f = reopen(cx, f.dir);
    assert_eq!((f.lane(cx, "Next"), f.lane(cx, "Side two")), (1, 0));

    f.pin(cx, None);
    assert_eq!(f.lane(cx, "Next"), 0);
    assert!(Settings::load(&f.settings()).pinned_branches.is_empty());
}

#[gpui_kit::test]
fn the_pin_goes_with_its_branch(cx: &mut TestAppContext) {
    let f = open(cx);
    f.pin(cx, Some(SIDE));
    assert_eq!(Settings::load(&f.settings()).pinned_branches.len(), 1);
    git(&f.repo(), &["branch", "-q", "-D", "side"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert!(Settings::load(&f.settings()).pinned_branches.is_empty());
    assert_eq!(f.lane(cx, "Next"), 0);
}
