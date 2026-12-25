#![cfg(unix)]
//! The `fluxio` command, run against an `open` that only writes down its arguments.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard, PoisonError};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/fluxio");

/// One test at a time: a script just written may still be busy in the fork of another test.
static ALONE: Mutex<()> = Mutex::new(());

struct Installed {
    _alone: MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
    app: PathBuf,
}

impl Installed {
    fn new() -> Self {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        // The folder has a space, as a user's may.
        let app = dir
            .path()
            .canonicalize()
            .unwrap()
            .join("My Apps/Fluxio.app");
        let resources = app.join("Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::copy(SCRIPT, resources.join("fluxio")).unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        symlink(resources.join("fluxio"), bin.join("fluxio")).unwrap();
        let open = bin.join("open");
        fs::write(&open, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            _alone: alone,
            dir,
            app,
        }
    }

    fn run(&self, folder: &Path, args: &[&str]) -> Output {
        let bin = self.dir.path().join("bin");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        Command::new(bin.join("fluxio"))
            .args(args)
            .current_dir(folder)
            .env("PATH", path)
            .output()
            .unwrap()
    }

    fn opens(&self, folder: &Path, args: &[&str]) -> String {
        let output = self.run(folder, args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn opens_the_app_it_comes_from_through_a_link() {
    let installed = Installed::new();
    let repo = fluxio_testkit::real_path(installed.dir.path()).join("my repo");
    fs::create_dir(&repo).unwrap();
    let expected = format!(
        "-n\n-a\n{}\n--args\n{}\n",
        installed.app.display(),
        repo.display()
    );
    assert_eq!(installed.opens(&repo, &[]), expected);
    assert_eq!(
        installed.opens(repo.parent().unwrap(), &["my repo"]),
        expected
    );
}

#[test]
fn refuses_a_folder_that_does_not_exist() {
    let installed = Installed::new();
    let output = installed.run(installed.dir.path(), &["nowhere"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
