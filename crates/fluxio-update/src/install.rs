//! Puts a new version in the place of the one that runs.
//!
//! What takes time is done while the user works; what is left for the moment Fluxio quits is short.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::{UpdateError, Version};

/// Beside the app that they replace: a move within a folder is done at once.
const NEW_APP: &str = ".Fluxio.new.app";
const OLD_APP: &str = ".Fluxio.old.app";
const NEW_IMAGE: &str = ".Fluxio.new.AppImage";
/// Opens a program once another one has ended, or after a while: `$1` is its number.
const REOPEN: &str = r#"
pid="$1"; shift
tries=0
while kill -0 "$pid" 2>/dev/null && [ "$tries" -lt 300 ]; do sleep 0.1; tries=$((tries + 1)); done
exec "$@"
"#;

/// How this Fluxio was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    /// An app, from the disk image.
    Mac(PathBuf),
    /// One file, wherever the user put it.
    AppImage(PathBuf),
    /// A folder that the installer looks after.
    Windows(PathBuf),
}

/// Why Fluxio cannot replace itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Opened from its disk image, or moved by macOS to a place that will not last.
    Misplaced,
    /// This account cannot write in the folder.
    Protected(PathBuf),
}

/// A version that only waits for Fluxio to quit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    installation: Installation,
    /// The new app, beside the old one; the installer on Windows.
    new: PathBuf,
    /// Where it goes.
    place: PathBuf,
}

impl Installation {
    /// `program` is what runs, and `app_image` the file it is in, if any.
    pub fn find(program: &Path, app_image: Option<&Path>) -> Option<Self> {
        if let Some(file) = app_image {
            return Some(Installation::AppImage(file.to_path_buf()));
        }
        let folder = program.parent()?;
        if folder.ends_with("Contents/MacOS") {
            return Some(Installation::Mac(folder.parent()?.parent()?.to_path_buf()));
        }
        // What the installer leaves to remove Fluxio.
        let is_installed = folder.join("unins000.exe").is_file();
        is_installed.then(|| Installation::Windows(folder.to_path_buf()))
    }

    pub fn obstacle(&self) -> Option<Obstacle> {
        let folder = match self {
            // The installer writes where it did before, for this account.
            Installation::Windows(_) => return None,
            Installation::Mac(app) if is_misplaced(app) => return Some(Obstacle::Misplaced),
            Installation::Mac(path) | Installation::AppImage(path) => path.parent()?,
        };
        // Only a try tells: rights come from the owner, the group, the lists and the disk.
        let trial = folder.join(format!(".fluxio-{}", std::process::id()));
        match std::fs::write(&trial, "") {
            Ok(()) => {
                let _ = std::fs::remove_file(&trial);
                None
            }
            Err(_) => Some(Obstacle::Protected(folder.to_path_buf())),
        }
    }

    /// Unpacks what was downloaded, up to the last step.
    pub fn prepare(
        &self,
        download: &Path,
        now: Version,
        next: Version,
    ) -> Result<Ready, UpdateError> {
        let (new, place) = match self {
            Installation::Mac(app) => {
                let new = app.with_file_name(NEW_APP);
                unpack(download, &new).inspect_err(|_| forget(&new))?;
                (new, app.clone())
            }
            Installation::AppImage(file) => {
                let new = file.with_file_name(NEW_IMAGE);
                let copied = std::fs::copy(download, &new).and_then(|_| allow_to_run(&new));
                copied.inspect_err(|_| forget(&new))?;
                (new, renamed(file, now, next))
            }
            Installation::Windows(folder) => (download.to_path_buf(), folder.clone()),
        };
        let installation = self.clone();
        Ok(Ready {
            installation,
            new,
            place,
        })
    }

    /// Removes what the last update left. The new version does it: by then it has started.
    pub fn tidy(&self) {
        let left = match self {
            Installation::Mac(app) => [OLD_APP, NEW_APP].map(|name| app.with_file_name(name)),
            Installation::AppImage(file) => [NEW_IMAGE; 2].map(|name| file.with_file_name(name)),
            Installation::Windows(_) => return,
        };
        left.iter().for_each(|path| forget(path));
    }
}

impl Ready {
    /// Puts the new version in place and, if asked, opens Fluxio again once this one has quit: the old
    /// version when it could not be replaced. It is short: Fluxio is about to end.
    pub fn install(&self, reopen: bool) -> io::Result<()> {
        if matches!(self.installation, Installation::Windows(_)) {
            return start(&mut self.setup(reopen));
        }
        let replaced = self.replace();
        if reopen {
            let app = self.app_after(&replaced);
            start(&mut self.reopening(app, std::process::id()))?;
        }
        replaced
    }

    /// The app to open: the old one is still there when it could not be replaced.
    fn app_after(&self, replaced: &io::Result<()>) -> &Path {
        match (replaced, &self.installation) {
            (Err(_), Installation::Mac(old) | Installation::AppImage(old)) => old,
            _ => &self.place,
        }
    }

    fn replace(&self) -> io::Result<()> {
        match &self.installation {
            Installation::Mac(app) => {
                let old = app.with_file_name(OLD_APP);
                forget(&old);
                std::fs::rename(app, &old)?;
                if let Err(error) = std::fs::rename(&self.new, app) {
                    std::fs::rename(&old, app)?;
                    return Err(error);
                }
                Ok(())
            }
            Installation::AppImage(file) => {
                std::fs::rename(&self.new, &self.place)?;
                match self.place == *file {
                    true => Ok(()),
                    false => std::fs::remove_file(file),
                }
            }
            Installation::Windows(_) => Ok(()),
        }
    }

    fn setup(&self, reopen: bool) -> Command {
        let mut command = Command::new(&self.new);
        command.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE"]);
        if reopen {
            command.arg("/REOPEN");
        }
        command
    }

    /// Opens the new version once the process with this number has ended.
    fn reopening(&self, app: &Path, process: u32) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", REOPEN, "sh", &process.to_string()]);
        if matches!(self.installation, Installation::Mac(_)) {
            command.args(["/usr/bin/open", "-n"]);
        }
        command.arg(app);
        command
    }
}

/// Starts a program that goes on without this one.
fn start(command: &mut Command) -> io::Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command.spawn().map(drop)
}

fn is_misplaced(app: &Path) -> bool {
    app.starts_with("/Volumes")
        || app
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
}

/// A name that says the version says the new one.
fn renamed(file: &Path, now: Version, next: Version) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match name.contains(&now.to_string()) {
        true => file.with_file_name(name.replace(&now.to_string(), &next.to_string())),
        false => file.to_path_buf(),
    }
}

/// Removes a file or a folder, if it is there.
fn forget(path: &Path) {
    let _ = match path.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    };
}

#[cfg(unix)]
fn allow_to_run(file: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn allow_to_run(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Copies the app out of a disk image, and checks that macOS will open it.
fn unpack(image: &Path, app: &Path) -> Result<(), UpdateError> {
    let volume = image.with_extension("volume");
    std::fs::create_dir_all(&volume)?;
    forget(app);
    let mut attach = Command::new("/usr/bin/hdiutil");
    attach.args([
        "attach",
        "-nobrowse",
        "-readonly",
        "-noautoopen",
        "-mountpoint",
    ]);
    insist(attach.arg(&volume).arg(image)).inspect_err(|_| forget(&volume))?;
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(volume.join("Fluxio.app"))
        .arg(app));
    let mut detach = Command::new("/usr/bin/hdiutil");
    // The app is out: an image that stays open does not stop the update.
    let _ = insist(detach.args(["detach", "-force"]).arg(&volume));
    let _ = std::fs::remove_dir(&volume);
    copied?;
    let mut verify = Command::new("/usr/bin/codesign");
    run(verify.args(["--verify", "--strict"]).arg(app))
        .map_err(|_| UpdateError::NotGenuine("the signature of the app"))
}

/// Runs a program again when it fails: macOS may say that a disk image is busy for a moment.
fn insist(command: &mut Command) -> Result<(), UpdateError> {
    for pause in [500, 1500] {
        if run(command).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(pause));
    }
    run(command)
}

fn run(command: &mut Command) -> Result<(), UpdateError> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let program = command.get_program().to_string_lossy().into_owned();
    Err(io::Error::other(format!("{program}: {said}")).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Version = Version(1, 0, 0);
    const NEXT: Version = Version(1, 1, 0);

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn write(path: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn each_system_knows_how_it_was_installed() {
        let dir = folder();
        let app = dir.path().join("Fluxio.app");
        let find = |program: &Path, image| Installation::find(program, image);
        let mac = find(&app.join("Contents/MacOS/fluxio"), None);
        assert_eq!(mac, Some(Installation::Mac(app)));

        let image = dir.path().join("Fluxio.AppImage");
        let linux = find(Path::new("/tmp/mount/usr/bin/fluxio"), Some(&image));
        assert_eq!(linux, Some(Installation::AppImage(image.clone())));

        let program = dir.path().join("fluxio.exe");
        assert_eq!(find(&program, None), None, "built from the sources");
        write(dir.path().join("unins000.exe"), "");
        let windows = Installation::Windows(dir.path().to_path_buf());
        assert_eq!(find(&program, None), Some(windows));
    }

    #[test]
    fn an_app_that_will_not_stay_is_not_replaced() {
        for app in [
            "/Volumes/Fluxio 1.0.0/Fluxio.app",
            "/private/var/folders/x/AppTranslocation/A-B/d/Fluxio.app",
        ] {
            let obstacle = Installation::Mac(app.into()).obstacle();
            assert_eq!(obstacle, Some(Obstacle::Misplaced), "{app}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_told() {
        let dir = folder();
        let image = |folder: &Path| Installation::AppImage(folder.join("Fluxio.AppImage"));
        assert_eq!(image(dir.path()).obstacle(), None);
        assert_eq!(names(dir.path()), Vec::<String>::new());
        let missing = dir.path().join("missing");
        let obstacle = image(&missing).obstacle();
        assert_eq!(obstacle, Some(Obstacle::Protected(missing)));
    }

    #[test]
    fn an_app_image_takes_the_place_and_the_name_of_the_old_one() {
        for (before, after) in [
            (
                "Fluxio-1.0.0-x86_64.AppImage",
                "Fluxio-1.1.0-x86_64.AppImage",
            ),
            ("fluxio", "fluxio"),
        ] {
            let (dir, downloads) = (folder(), folder());
            let file = write(dir.path().join(before), "old");
            let download = write(downloads.path().join("Fluxio.AppImage"), "new");
            let installation = Installation::AppImage(file.clone());
            let ready = installation.prepare(&download, NOW, NEXT).unwrap();
            assert_eq!(read(&file), "old", "nothing moves before Fluxio quits");
            ready.install(false).unwrap();
            assert_eq!(names(dir.path()), [after]);
            let place = dir.path().join(after);
            assert_eq!(read(&place), "new");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = place.metadata().unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o755);
            }
        }
    }

    /// A version ready for the app of this folder, without a disk image.
    fn ready_app(folder: &Path) -> (PathBuf, Ready) {
        let app = folder.join("Fluxio.app");
        write(app.join("Contents/version"), "old");
        let ready = Ready {
            installation: Installation::Mac(app.clone()),
            new: folder.join(NEW_APP),
            place: app.clone(),
        };
        (app, ready)
    }

    #[test]
    fn an_app_is_replaced_and_the_old_one_goes_at_the_next_start() {
        let dir = folder();
        let (app, ready) = ready_app(dir.path());
        write(ready.new.join("Contents/version"), "new");
        ready.install(false).unwrap();
        assert_eq!(read(&app.join("Contents/version")), "new");
        assert_eq!(names(dir.path()), [OLD_APP, "Fluxio.app"]);
        Installation::Mac(app).tidy();
        assert_eq!(names(dir.path()), ["Fluxio.app"]);
    }

    #[test]
    fn an_app_that_cannot_be_replaced_stays() {
        let dir = folder();
        let (app, ready) = ready_app(dir.path());
        assert!(ready.install(false).is_err(), "there is no new one");
        assert_eq!(read(&app.join("Contents/version")), "old");
        assert_eq!(names(dir.path()), ["Fluxio.app"]);
    }

    #[test]
    fn a_damaged_disk_image_changes_nothing() {
        let dir = folder();
        let (app, _) = ready_app(dir.path());
        let downloads = folder();
        let image = write(downloads.path().join("Fluxio.dmg"), "not a disk image");
        let refused = Installation::Mac(app.clone()).prepare(&image, NOW, NEXT);
        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(read(&app.join("Contents/version")), "old");
        assert_eq!(names(dir.path()), ["Fluxio.app"]);
        assert_eq!(names(downloads.path()), ["Fluxio.dmg"]);
    }

    #[test]
    fn the_old_version_opens_again_when_it_could_not_be_replaced() {
        let dir = folder();
        let old = write(dir.path().join("Fluxio-1.0.0.AppImage"), "old");
        let download = write(dir.path().join("download"), "new");
        let installation = Installation::AppImage(old.clone());
        let ready = installation.prepare(&download, NOW, NEXT).unwrap();
        installation.tidy();
        let replaced = ready.replace();
        assert!(replaced.is_err(), "there is no new one");
        assert_eq!(ready.app_after(&replaced), old);

        let ready = installation.prepare(&download, NOW, NEXT).unwrap();
        let replaced = ready.replace();
        let new = dir.path().join("Fluxio-1.1.0.AppImage");
        assert_eq!(ready.app_after(&replaced), new);
        assert_eq!(read(&new), "new");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_tells_why() {
        let sh = |script: &str| run(Command::new("/bin/sh").args(["-c", script]));
        assert!(sh("exit 0").is_ok());
        let error = sh("echo no room left >&2; exit 1").unwrap_err();
        assert!(error.to_string().contains("no room left"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_is_busy_is_run_again() {
        let dir = folder();
        let tries = dir.path().join("tries");
        let sh = |enough: usize| {
            let script = "echo x >>\"$0\"; test $(wc -l <\"$0\") -ge $1";
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]).arg(&tries);
            insist(command.arg(enough.to_string()))
        };
        assert!(sh(2).is_ok());
        assert_eq!(read(&tries).lines().count(), 2, "no more than needed");
        assert!(sh(9).is_err());
        assert_eq!(
            read(&tries).lines().count(),
            5,
            "it does not insist for ever"
        );
    }

    #[test]
    fn the_installer_asks_nothing() {
        let installation = Installation::Windows("/apps/Fluxio".into());
        let setup = Path::new("/downloads/setup.exe");
        let ready = installation.prepare(setup, NOW, NEXT).unwrap();
        for (reopen, last) in [(false, "/UPDATE"), (true, "/REOPEN")] {
            let command = ready.setup(reopen);
            assert_eq!(command.get_program(), setup.as_os_str());
            let args: Vec<_> = command.get_args().collect();
            assert!(args.contains(&"/VERYSILENT".as_ref()), "{args:?}");
            assert_eq!(args.last().unwrap(), &last);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_new_version_opens_once_the_old_one_has_ended() {
        let dir = folder();
        let report = dir.path().join("report");
        let program = dir.path().join("a new Fluxio");
        let text = format!("#!/bin/sh\necho opened >'{}'\n", report.display());
        let program = write(program, &text);
        allow_to_run(&program).unwrap();
        let ready = Ready {
            installation: Installation::AppImage(program.clone()),
            new: program.clone(),
            place: program,
        };
        let mut old = Command::new("sleep").arg("60").spawn().unwrap();
        start(&mut ready.reopening(&ready.place, old.id())).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!report.exists(), "opened beside the old one");
        old.kill().unwrap();
        old.wait().unwrap();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !report.exists() {
            assert!(std::time::Instant::now() < limit, "never opened");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_comes_out_of_its_disk_image_only_if_macos_would_open_it() {
        let (dir, content) = (folder(), folder());
        let (app, _) = ready_app(dir.path());
        let new = content.path().join("Fluxio.app");
        let program = write(new.join("Contents/MacOS/fluxio"), "#!/bin/sh\n");
        allow_to_run(&program).unwrap();
        let plist = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
            <key>CFBundleExecutable</key><string>fluxio</string>\
            <key>CFBundleIdentifier</key><string>test.fluxio</string></dict></plist>";
        write(new.join("Contents/Info.plist"), plist);
        write(new.join("Contents/Resources/version"), "new");
        run(Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&new))
        .unwrap();
        let image = |name: &str| {
            let image = dir.path().join(name);
            let mut create = Command::new("hdiutil");
            create
                .args(["create", "-quiet", "-srcfolder"])
                .arg(content.path());
            insist(create.arg(&image)).unwrap();
            image
        };
        let installation = Installation::Mac(app.clone());
        let ready = installation.prepare(&image("good.dmg"), NOW, NEXT).unwrap();
        ready.install(false).unwrap();
        assert_eq!(read(&app.join("Contents/Resources/version")), "new");

        write(
            new.join("Contents/Resources/version"),
            "changed after the signature",
        );
        let refused = installation.prepare(&image("bad.dmg"), NOW, NEXT);
        assert!(
            matches!(refused, Err(UpdateError::NotGenuine(_))),
            "{refused:?}"
        );
        assert!(!dir.path().join(NEW_APP).exists());
        assert_eq!(read(&app.join("Contents/Resources/version")), "new");
    }
}
