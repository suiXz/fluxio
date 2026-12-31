mod common;

use common::{menu_items, menu_names};
use fluxio_app::ui::actions::install_menus;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn menus_are_in_english(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_menus(cx);
        assert_eq!(
            menu_names(cx),
            ["Fluxio", "File", "View", "Repository", "Help"]
        );
        assert!(menu_items(cx, "Fluxio").contains(&"Quit Fluxio".to_string()));
        assert!(menu_items(cx, "View").contains(&"Actual Size (100%)".to_string()));
        assert!(menu_items(cx, "Repository").contains(&"Undo Last Action".to_string()));
    });
}
