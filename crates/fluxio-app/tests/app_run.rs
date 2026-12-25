#![cfg(target_os = "linux")]
//! What starts Fluxio in its AppImage, run against a Fluxio that only writes down what it is given.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const APP_RUN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/linux/AppRun");

struct Image {
    dir: tempfile::TempDir,
}

impl Image {
    /// The content of an AppImage, in a folder with a space, as a user's may have.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let image = Self { dir };
        let bin = image.root().join("usr/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::copy(APP_RUN, image.root().join("AppRun")).unwrap();
        // Written then moved: a test that starts a program meanwhile would keep the file busy.
        let (draft, program) = (bin.join("draft"), bin.join("fluxio"));
        let text = "#!/bin/sh\n\
                    { printf '%s\\n' \"$@\"; env | grep -E '^(APP|ARGV0|OWD)'; echo end; } >\"$REPORT\"\n\
                    echo shown\n";
        fs::write(&draft, text).unwrap();
        fs::set_permissions(&draft, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(draft, program).unwrap();
        image
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("mount point")
    }

    fn report(&self) -> PathBuf {
        self.dir.path().join("report")
    }

    /// Runs it as an AppImage does when it is called `name`.
    fn run(&self, name: &str, folder: &Path, args: &[&str]) -> Output {
        Command::new("sh")
            .arg(self.root().join("AppRun"))
            .args(args)
            .current_dir(folder)
            .env("REPORT", self.report())
            .env("APPIMAGE", "/apps/My Fluxio.AppImage")
            .env("APPDIR", self.root())
            .env("ARGV0", name)
            .env("OWD", folder)
            .output()
            .unwrap()
    }

    /// What Fluxio was given, once it has written it all.
    fn given(&self) -> Vec<String> {
        let start = Instant::now();
        loop {
            let text = fs::read_to_string(self.report()).unwrap_or_default();
            if let Some(given) = text.strip_suffix("end\n") {
                return given.lines().map(str::to_owned).collect();
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{text:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn an_opened_app_image_knows_its_file_and_keeps_its_variables_to_itself() {
    let image = Image::new();
    let folder = image.dir.path();
    let output = image.run("./Fluxio-1.0.0-x86_64.AppImage", folder, &["a b"]);
    assert_eq!(
        image.given(),
        ["--app-image", "/apps/My Fluxio.AppImage", "a b"]
    );
    // It stays with the terminal, which shows what it says.
    assert_eq!(output.stdout, b"shown\n");
}

#[test]
fn the_command_opens_a_folder_and_frees_the_terminal() {
    let image = Image::new();
    let folder = fluxio_testkit::real_path(image.dir.path());
    for (name, args, target) in [
        ("fluxio", vec![], folder.clone()),
        ("fluxio", vec!["mount point"], folder.join("mount point")),
        (
            "/home/alice/.local/bin/fluxio",
            vec![".."],
            folder.parent().unwrap().to_owned(),
        ),
    ] {
        let _ = fs::remove_file(image.report());
        let output = image.run(name, &folder, &args);
        assert!(
            output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
        let target = target.to_str().unwrap();
        assert_eq!(
            image.given(),
            ["--app-image", "/apps/My Fluxio.AppImage", target]
        );
    }
}

#[test]
fn a_folder_that_does_not_exist_is_told_in_the_terminal() {
    let image = Image::new();
    let output = image.run("fluxio", image.dir.path(), &["missing"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing"));
    assert!(!image.report().exists());
}
