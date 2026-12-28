mod common;

use common::{open_demo, resize, with_git};
use fluxio_app::ui::actions::ShowHooks;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::reset::ResetMode;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Context, ElementId, Entity, Pixels, Point, TestAppContext,
    Window, point, px,
};

struct Fixture {
    _dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, _demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    Fixture {
        _dir: dir,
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
            self.view.update(cx, |view, cx| act(view, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn bounds(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            // The first frame measures, the second one shows.
            window.render_frame(cx);
            window.render_frame(cx);
            window.find(id).bounds()
        })
        .unwrap()
    }

    fn drag(&self, cx: &mut TestAppContext, from: Point<Pixels>, x: f32, y: f32) {
        cx.update_window(self.handle, |_, window, cx| {
            window.drag(from, from + point(px(x), px(y)), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn drag_title(&self, cx: &mut TestAppContext, x: f32, y: f32) {
        let title = self.bounds(cx, "prompt-title").center();
        self.drag(cx, title, x, y);
    }
}

fn ask_branch(view: &mut RepoView, window: &mut Window, cx: &mut Context<RepoView>) {
    let head = view.snapshot().unwrap().commits[0].id.clone();
    view.ask_new_branch(head, window, cx);
}

/// Asks to put the branch back on the commit of a row.
fn ask_reset(fixture: &Fixture, cx: &mut TestAppContext) {
    fixture.act(cx, |view, window, cx| {
        let to = view.snapshot().unwrap().commits[6].id.clone();
        view.ask_reset(to, "there".into(), ResetMode::Soft, window, cx);
    });
    cx.executor().run_until_parked();
}

fn show_hooks(fixture: &Fixture, cx: &mut TestAppContext) {
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(ShowHooks), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_card_opens_in_the_middle_and_follows_its_title(cx: &mut TestAppContext) {
    let fixture = open(cx);
    ask_reset(&fixture, cx);
    let middle = fixture.bounds(cx, "prompt");
    fixture.drag_title(cx, 150., 40.);
    let moved = fixture.bounds(cx, "prompt");
    assert_eq!(moved.origin, middle.origin + point(px(150.), px(40.)));
    assert_eq!(moved.size, middle.size);
    // From where it is, not from the middle.
    fixture.drag_title(cx, -50., -20.);
    let moved = fixture.bounds(cx, "prompt");
    assert_eq!(moved.origin, middle.origin + point(px(100.), px(20.)));
}

#[gpui_kit::test]
fn the_next_card_opens_in_the_middle(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.act(cx, ask_branch);
    let middle = fixture.bounds(cx, "prompt");
    fixture.drag_title(cx, 200., 100.);
    assert_ne!(fixture.bounds(cx, "prompt"), middle);
    fixture.act(cx, |view, _, cx| view.close_prompt(cx));
    cx.update_window(fixture.handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    fixture.act(cx, ask_branch);
    assert_eq!(fixture.bounds(cx, "prompt"), middle);
}

#[gpui_kit::test]
fn another_question_at_once_opens_in_the_middle(cx: &mut TestAppContext) {
    let fixture = open(cx);
    ask_reset(&fixture, cx);
    fixture.drag_title(cx, 200., 30.);
    fixture.act(cx, ask_branch);
    let card = fixture.bounds(cx, "prompt").center();
    let whole = fixture.bounds(cx, "toolbar");
    assert!((card.x - whole.center().x).abs() <= px(1.), "{card:?}");
}

#[gpui_kit::test]
fn a_card_never_leaves_the_window(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.act(cx, ask_branch);
    let top = fixture.bounds(cx, "toolbar").top();
    fixture.drag_title(cx, -2000., -2000.);
    let card = fixture.bounds(cx, "prompt");
    assert_eq!((card.left(), card.top()), (px(0.), top));
    fixture.drag_title(cx, 4000., 4000.);
    let card = fixture.bounds(cx, "prompt");
    assert_eq!((card.right(), card.bottom()), (px(1200.), px(800.)));
    resize(cx, fixture.handle, 900., 600.);
    let card = fixture.bounds(cx, "prompt");
    assert_eq!((card.right(), card.bottom()), (px(900.), px(600.)));
}

#[gpui_kit::test]
fn a_card_left_close_to_the_middle_goes_back_to_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.act(cx, ask_branch);
    let middle = fixture.bounds(cx, "prompt");
    fixture.drag_title(cx, 100., 80.);
    fixture.drag_title(cx, -96., -83.);
    assert_eq!(fixture.bounds(cx, "prompt"), middle);
}

#[gpui_kit::test]
fn only_the_title_moves_a_card(cx: &mut TestAppContext) {
    let fixture = open(cx);
    ask_reset(&fixture, cx);
    let middle = fixture.bounds(cx, "prompt");
    let text = fixture.bounds(cx, "prompt-text").center();
    fixture.drag(cx, text, 120., 60.);
    fixture.drag(cx, point(px(20.), px(400.)), 120., 60.);
    assert_eq!(fixture.bounds(cx, "prompt"), middle);
}

#[gpui_kit::test]
fn the_graph_behind_a_moved_card_takes_no_click(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.act(cx, ask_branch);
    fixture.drag_title(cx, 300., 200.);
    let selected = cx.update(|cx| fixture.view.read(cx).selected_row());
    let row = fixture.bounds(cx, ("commit-row", 4usize)).center();
    let card = fixture.bounds(cx, "prompt");
    assert!(!card.contains(&row), "{card:?} hides {row:?}");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.pointer_move(row, None, cx);
        window.pointer_down(row, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(row, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| fixture.view.read(cx).selected_row()),
        selected
    );
    assert_eq!(fixture.bounds(cx, "prompt"), card);
}

#[gpui_kit::test]
fn the_window_of_the_hooks_moves_by_its_title(cx: &mut TestAppContext) {
    let fixture = open(cx);
    resize(cx, fixture.handle, 1600., 1000.);
    show_hooks(&fixture, cx);
    let middle = fixture.bounds(cx, "hooks-window");
    let title = fixture.bounds(cx, "hooks-title").center();
    fixture.drag(cx, title, 60., 30.);
    let moved = fixture.bounds(cx, "hooks-window");
    assert_eq!(moved.origin, middle.origin + point(px(60.), px(30.)));
}

#[gpui_kit::test]
fn a_card_over_another_moves_alone(cx: &mut TestAppContext) {
    let fixture = open(cx);
    resize(cx, fixture.handle, 1600., 1000.);
    show_hooks(&fixture, cx);
    let title = fixture.bounds(cx, "hooks-title").center();
    fixture.drag(cx, title, 60., 30.);
    let under = fixture.bounds(cx, "hooks-window");
    fixture.act(cx, ask_branch);
    let middle = fixture.bounds(cx, "prompt");
    fixture.drag_title(cx, 100., 80.);
    let moved = fixture.bounds(cx, "prompt");
    assert_eq!(moved.origin, middle.origin + point(px(100.), px(80.)));
    assert_eq!(fixture.bounds(cx, "hooks-window"), under);
}
