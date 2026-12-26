mod common;

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use common::{git, open_repo};
use fluxio_app::ui::image_diff::ImageWay;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

const POINTER: &str = "version https://git-lfs.github.com/spec/v1
oid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393
size 14680064
";

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::new();
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 40, 40, 255]));
    let mut file = Cursor::new(&mut data);
    image.write_to(&mut file, image::ImageFormat::Png).unwrap();
    data
}

/// Opens the diff of a file committed as `old` then changed on disk to `new`.
fn open_change(
    cx: &mut TestAppContext,
    name: &str,
    old: Option<&[u8]>,
    new: &[u8],
) -> (tempfile::TempDir, AnyWindowHandle, Entity<RepoView>) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, data: &[u8]| std::fs::write(dir.path().join(name), data).unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    write("readme", b"text\n");
    if let Some(old) = old {
        write(name, old);
    }
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "First"]);
    write(name, new);
    let (handle, view) = open(cx, dir.path());
    (dir, handle, view)
}

fn open(cx: &mut TestAppContext, dir: &Path) -> (AnyWindowHandle, Entity<RepoView>) {
    let reader = Arc::new(fluxio_git::GixRepository::open(dir).unwrap());
    let (handle, view) = open_repo(cx, reader, dir, &dir.join(".git/settings"));
    common::resize(cx, handle, 1200., 800.);
    click(cx, handle, "working-row");
    click(cx, handle, ("unstaged-file", 0usize));
    (handle, view)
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

fn label(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> Option<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let found = window.try_find(id)?;
        Some(found.label().unwrap_or_default().to_owned())
    })
    .unwrap()
}

#[gpui_kit::test]
fn both_versions_are_compared_in_three_ways(cx: &mut TestAppContext) {
    let (_dir, handle, view) = open_change(cx, "logo.png", Some(&png(320, 200)), &png(640, 400));
    let old = label(cx, handle, "image-old").unwrap();
    assert!(old.starts_with("Before, 320 × 200, "), "{old}");
    let new = label(cx, handle, "image-new").unwrap();
    assert!(new.starts_with("After, 640 × 400, "), "{new}");
    assert_eq!(label(cx, handle, "image-slider"), None);
    // Nothing of what is for lines.
    assert_eq!(label(cx, handle, "diff-blame"), None);
    assert!(label(cx, handle, "diff-history").is_some());

    for (button, way) in [
        ("image-slide", ImageWay::Slide),
        ("image-overlay", ImageWay::Overlay),
    ] {
        click(cx, handle, button);
        assert_eq!(view.read_with(cx, |view, _| view.image_way()), way);
        assert!(label(cx, handle, "image-slider").is_some());
        assert_eq!(label(cx, handle, "image-old"), None);
    }
}

#[gpui_kit::test]
fn an_image_alone_has_nothing_to_compare(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open_change(cx, "logo.png", None, &png(32, 20));
    let new = label(cx, handle, "image-new").unwrap();
    assert!(new.starts_with("New image, 32 × 20, "), "{new}");
    assert_eq!(label(cx, handle, "image-slide"), None);
}

#[gpui_kit::test]
fn a_file_that_only_has_the_name_of_an_image_stays_binary(cx: &mut TestAppContext) {
    let (_dir, handle, view) = open_change(cx, "logo.png", Some(b"\0one"), b"\0two");
    assert_eq!(label(cx, handle, "diff-images"), None);
    view.read_with(cx, |view, _| assert!(view.shown_pictures().is_none()));
}

#[gpui_kit::test]
fn a_drawing_shows_its_image_then_its_text(cx: &mut TestAppContext) {
    let svg = |side: u32| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\">\n<rect width=\"9\" height=\"9\"/>\n</svg>\n"
        )
    };
    let (old, new) = (svg(24), svg(48));
    let (_dir, handle, _view) = open_change(cx, "logo.svg", Some(old.as_bytes()), new.as_bytes());
    let shown = label(cx, handle, "image-new").unwrap();
    assert!(shown.starts_with("After, 48 × 48, "), "{shown}");
    click(cx, handle, "image-as-text");
    assert_eq!(label(cx, handle, "diff-images"), None);
    assert!(label(cx, handle, "diff-blame").is_some());
    click(cx, handle, "image-as-image");
    assert!(label(cx, handle, "diff-images").is_some());
}

#[gpui_kit::test]
fn an_image_kept_by_git_lfs_is_got_only_when_asked(cx: &mut TestAppContext) {
    let other = POINTER.replace("14680064", "15099494");
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    write(".gitattributes", "*.png filter=lfs diff=lfs -text\n");
    for text in [POINTER, &other] {
        // Without the filter, the pointer itself is recorded.
        write("logo.png", text);
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "Logo"]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let settings = dir.path().join(".git/settings");
    let (handle, view) = open_repo(cx, reader, dir.path(), &settings);
    common::resize(cx, handle, 1200., 800.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.select_row(0, cx));
        view.update(cx, |view, cx| view.open_diff("logo.png".into(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let asked = label(cx, handle, "image-question").unwrap();
    assert_eq!(
        asked,
        "Image kept by Git LFS, not downloaded yet. Before: 14.0 MiB. After: 14.4 MiB."
    );
    assert!(label(cx, handle, "image-download").is_some());
}
