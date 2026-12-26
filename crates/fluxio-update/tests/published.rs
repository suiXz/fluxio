//! From the release to the file, over a real connection.

mod common;

use std::sync::atomic::AtomicBool;

use common::{Published, SYSTEM};
use fluxio_update::download::{clean, download};
use fluxio_update::{UpdateError, Version};

fn names(folder: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_last_release_is_found_and_downloaded() {
    let published = Published::new(b"the new Fluxio");
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().join("updates");
    let release = published.source().latest().unwrap();
    assert_eq!(release.version, Version(1, 1, 0));
    assert_eq!(release.notes, "- Faster");

    let mut come = Vec::new();
    let stopped = AtomicBool::new(false);
    let get = |heard: &mut dyn FnMut(u64)| {
        download(
            &published.source(),
            &release,
            SYSTEM,
            &folder,
            &stopped,
            heard,
        )
        .unwrap()
    };
    let file = get(&mut |bytes| come.push(bytes));
    assert_eq!(std::fs::read(&file).unwrap(), b"the new Fluxio");
    assert_eq!(come.last(), Some(&14));
    assert_eq!(names(&folder), ["fluxio-1.1.0"]);

    // It is there: nothing comes a second time.
    let asked = published.asked().len();
    assert_eq!(get(&mut |_| panic!("downloaded twice")), file);
    assert_eq!(published.asked().len(), asked);
}

#[test]
fn a_damaged_file_is_downloaded_again() {
    let published = Published::new(b"the new Fluxio");
    let folder = tempfile::tempdir().unwrap();
    let place = folder.path().join("fluxio-1.1.0");
    std::fs::write(&place, "the old Fluxio").unwrap();
    let release = published.source().latest().unwrap();
    let stopped = AtomicBool::new(false);
    let file = download(
        &published.source(),
        &release,
        SYSTEM,
        folder.path(),
        &stopped,
        |_| {},
    );
    assert_eq!(std::fs::read(file.unwrap()).unwrap(), b"the new Fluxio");
}

#[test]
fn another_file_than_the_published_one_is_refused() {
    for other in [
        &b"a bad Fluxio!!"[..],
        b"short",
        b"much longer than what was published",
    ] {
        let published = Published::new(b"the new Fluxio");
        let release = published.source().latest().unwrap();
        published.replace("/download/v1.1.0/fluxio-1.1.0", other);
        let folder = tempfile::tempdir().unwrap();
        let stopped = AtomicBool::new(false);
        let file = download(
            &published.source(),
            &release,
            SYSTEM,
            folder.path(),
            &stopped,
            |_| {},
        );
        assert!(matches!(file, Err(UpdateError::NotGenuine(_))), "{file:?}");
        assert_eq!(names(folder.path()), Vec::<String>::new());
    }
}

#[test]
fn a_release_signed_by_someone_else_is_refused() {
    let published = Published::new(b"the new Fluxio");
    let other = Published::new(b"a bad Fluxio");
    published.replace("/latest/download/update.json", &other.description());
    let latest = published.source().latest();
    assert!(matches!(
        latest,
        Err(UpdateError::NotGenuine("the signature"))
    ));
}

#[test]
fn a_server_without_a_release_is_out_of_reach() {
    let published = Published::new(b"the new Fluxio");
    published.remove("/latest/download/update.json");
    let latest = published.source().latest();
    assert!(matches!(latest, Err(UpdateError::Unreachable(_))));
}

#[test]
fn a_download_stops_when_asked_and_leaves_nothing() {
    let published = Published::new(&[7; 1_000_000]);
    let release = published.source().latest().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let stopped = AtomicBool::new(false);
    let stop = |_| stopped.store(true, std::sync::atomic::Ordering::Relaxed);
    let file = download(
        &published.source(),
        &release,
        SYSTEM,
        folder.path(),
        &stopped,
        stop,
    );
    assert!(matches!(file, Err(UpdateError::Stopped)));
    assert_eq!(names(folder.path()), Vec::<String>::new());
}

#[test]
fn a_release_without_this_system_says_so() {
    let published = Published::new(b"the new Fluxio");
    let release = published.source().latest().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let stopped = AtomicBool::new(false);
    let source = published.source();
    let file = download(
        &source,
        &release,
        "plan9-mips",
        folder.path(),
        &stopped,
        |_| {},
    );
    assert!(matches!(file, Err(UpdateError::NoFile)));
}

#[test]
fn old_downloads_are_cleaned() {
    let folder = tempfile::tempdir().unwrap();
    let [old, kept] = ["fluxio-1.0.0", "fluxio-1.1.0"].map(|name| folder.path().join(name));
    for file in [&old, &kept] {
        std::fs::write(file, "a").unwrap();
    }
    clean(folder.path(), Some(&kept));
    assert_eq!(names(folder.path()), ["fluxio-1.1.0"]);
    clean(&folder.path().join("never made"), None);
}
