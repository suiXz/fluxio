use fluxio_app::ui::icons;
use gpui_kit::AssetSource;

#[test]
fn icons_in_use_are_bundled() {
    for icon in icons::ALL {
        let path = icon.path();
        let bundled = gpui_kit::assets::Assets.load(&path).unwrap();
        assert!(bundled.is_some(), "{path} is not bundled");
    }
}
