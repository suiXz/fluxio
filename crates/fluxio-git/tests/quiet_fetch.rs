mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::{git, make_demo};
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::quiet_fetch::last_fetch;
use fluxio_testkit::WebServer;

static NEVER: AtomicBool = AtomicBool::new(false);

fn git_in(root: &Path) -> Git {
    Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_owned(),
    }
}

/// The demo repository, and the one it fetches from.
fn demo() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let origin = PathBuf::from(git(&demo, &["remote", "get-url", "origin"]).trim());
    (dir, demo, origin)
}

#[test]
fn it_tells_whether_something_has_come() {
    let (_dir, demo, origin) = demo();
    let quiet = git_in(&demo);
    quiet.fetch_quietly(true, &NEVER).unwrap();
    assert_eq!(quiet.fetch_quietly(true, &NEVER), Ok(false));
    git(&origin, &["branch", "brand-new", "main"]);
    assert_eq!(quiet.fetch_quietly(true, &NEVER), Ok(true));
    git(&demo, &["rev-parse", "refs/remotes/origin/brand-new"]);
}

#[test]
fn it_leaves_what_the_last_fetch_of_the_user_wrote() {
    let (_dir, demo, _) = demo();
    let file = demo.join(".git/FETCH_HEAD");
    let _ = std::fs::remove_file(&file);
    assert_eq!(last_fetch(&demo), None);
    let quiet = git_in(&demo);
    quiet.fetch_quietly(true, &NEVER).unwrap();
    assert!(!file.exists());
    quiet.run(&GitAction::Fetch { remote: None }).unwrap();
    assert!(last_fetch(&demo).is_some());
    // As a fetch that fails does.
    std::fs::write(&file, "").unwrap();
    assert_eq!(last_fetch(&demo), None);
}

#[test]
fn a_login_that_nobody_gives_is_a_failure() {
    let (dir, demo, _) = demo();
    let server = WebServer::start(dir.path(), "me", "token");
    let url = server.address("nowhere");
    git(&demo, &["remote", "set-url", "origin", &url]);
    // A program of the user that would open a window.
    git(&demo, &["config", "core.askPass", "/gone/window"]);
    git(&demo, &["config", "credential.helper", ""]);
    let failure = git_in(&demo).fetch_quietly(true, &NEVER).unwrap_err();
    let problem = failure.problem.as_ref();
    let expected = matches!(
        problem,
        Some(GitProblem::MissingCredentials | GitProblem::LoginRefused(_))
    );
    assert!(expected, "{failure:?}");
    assert!(!failure.message.contains("/gone/window"), "{failure:?}");
}

/// Git is stopped while it waits for the other side, which never answers.
#[cfg(unix)]
#[test]
fn stopped_it_leaves_no_lock() {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use fluxio_git::journal::Journal;

    let (dir, demo, _) = demo();
    let started = dir.path().join("started");
    let waits = format!("touch '{}'; sleep 60; git-upload-pack", started.display());
    git(&demo, &["config", "remote.origin.uploadpack", &waits]);
    let mut quiet = git_in(&demo);
    let journal = Journal::default();
    quiet.env.journal = Some(journal.clone());
    let cancelled = AtomicBool::new(false);
    let failure = std::thread::scope(|scope| {
        let fetch = scope.spawn(|| quiet.fetch_quietly(true, &cancelled).unwrap_err());
        while !started.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        cancelled.store(true, Ordering::Relaxed);
        fetch.join().unwrap()
    });
    assert_eq!(failure, Default::default());
    let ran = journal.take();
    assert_eq!(ran.len(), 1);
    assert!(ran[0].lasted < Duration::from_secs(20));
    let left = std::fs::read_dir(demo.join(".git")).unwrap();
    let names = left.map(|file| file.unwrap().file_name().into_string().unwrap());
    let locks: Vec<_> = names.filter(|name| name.ends_with(".lock")).collect();
    assert_eq!(locks, Vec::<String>::new());
}
