//! What the details of a commit say of its signature.

mod common;

use std::process::Command;
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::git_choice::search_again;
use fluxio_app::ui::connections::SshFolder;
use fluxio_git::GixRepository;
use fluxio_testkit::slashed;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};

fn signature(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Option<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let line = window.try_find("detail-signature")?;
        Some(line.label().unwrap_or_default().to_owned())
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_signed_commit_says_who_signed_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (repo, keys) = (dir.path().join("repo"), dir.path().join("keys"));
    for folder in [&repo, &keys] {
        std::fs::create_dir(folder).unwrap();
    }
    let key = keys.join("id_test");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "alice", "-f"])
        .arg(&key)
        .status();
    assert!(made.unwrap().success());
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "plain"]);
    let public = format!("user.signingKey={}.pub", slashed(&key));
    let signs = ["-c", "gpg.format=ssh", "-c", &public, "commit", "-q", "-S"];
    git(
        &repo,
        &[&signs[..], &["--allow-empty", "-m", "signed"]].concat(),
    );
    cx.update(|cx| cx.set_global(SshFolder(keys.clone())));
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    cx.update(search_again);
    view.update(cx, |view, cx| view.select_row(1, cx));
    cx.run_until_parked();
    assert_eq!(signature(cx, handle), None);
    view.update(cx, |view, cx| view.select_row(0, cx));
    cx.run_until_parked();
    // This git has no email address: the key gives its name.
    let said = signature(cx, handle).unwrap();
    assert_eq!(said, "Signed by id_test\nSSH key id_test");
}
