mod common;

use gpui_kit::component::ActiveTheme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

#[gpui_kit::test]
fn opens_a_dark_window(cx: &mut TestAppContext) {
    let (handle, _) = common::open_test_window(cx, |_, cx| cx.new(|_| fluxio_app::ui::Placeholder));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("placeholder").label(), Some("Fluxio"));
    })
    .unwrap();
    cx.update(|cx| assert!(cx.theme().is_dark()));
}
