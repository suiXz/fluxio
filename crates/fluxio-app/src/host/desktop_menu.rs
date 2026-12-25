//! The entry of Fluxio in the menu of a Linux desktop. An AppImage is a file that the user puts where
//! they want: nothing else gives it one.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::{App, Global};

use super::apps::desktop_entry::DesktopEntry;
use super::apps::linux;

/// The entry the AppImage carries, which starts a program named `fluxio`.
const ENTRY: &str = include_str!("../../../../packaging/linux/io.github.suixz.fluxio.desktop");
const ICON: &[u8] = include_bytes!("../../assets/icon.png");

/// The running AppImage and its files in the menu; replaced in tests.
#[derive(Clone, Debug)]
pub struct DesktopMenu {
    app_image: PathBuf,
    entry: PathBuf,
    icon: PathBuf,
}

impl Global for DesktopMenu {}

impl DesktopMenu {
    /// `data` is the folder where the desktop looks for what the user installed for themselves.
    pub fn new(app_image: &Path, data: &Path) -> Self {
        Self {
            app_image: app_image.to_path_buf(),
            entry: data.join("applications/io.github.suixz.fluxio.desktop"),
            icon: data.join("icons/hicolor/256x256/apps/io.github.suixz.fluxio.png"),
        }
    }

    /// In the menu of a user with this home folder and these variables.
    pub fn of_user(
        app_image: &Path,
        home: &Path,
        variable: &dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        Self::new(app_image, &linux::own_data(home, variable))
    }

    pub fn is_installed(&self) -> bool {
        self.entry.is_file()
    }

    pub fn install(&self) -> io::Result<()> {
        let entry = entry_for(&self.app_image).ok_or(io::ErrorKind::InvalidFilename)?;
        for (file, content) in [(&self.icon, ICON), (&self.entry, entry.as_bytes())] {
            std::fs::create_dir_all(file.parent().unwrap_or(file))?;
            std::fs::write(file, content)?;
        }
        Ok(())
    }

    pub fn remove(&self) -> io::Result<()> {
        [&self.entry, &self.icon].into_iter().try_for_each(|file| {
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        })
    }

    /// The entry starts this AppImage from now on, when it started one that moved or an older one.
    pub fn follow(&self) -> io::Result<()> {
        let Ok(entry) = std::fs::read_to_string(&self.entry) else {
            return Ok(());
        };
        let started = DesktopEntry::read(&entry).program();
        match started.is_some_and(|program| Path::new(&program) == self.app_image) {
            true => Ok(()),
            false => self.install(),
        }
    }
}

/// The entry that starts this file; a name that is not text cannot be written there.
fn entry_for(app_image: &Path) -> Option<String> {
    let path = value(app_image.to_str()?);
    let command = value(&quoted(app_image.to_str()?));
    let lines = ENTRY.lines().map(|line| match line.split_once('=') {
        Some(("Exec", _)) => format!("Exec={command} %f\n"),
        Some(("TryExec", _)) => format!("TryExec={path}\n"),
        _ => format!("{line}\n"),
    });
    Some(lines.collect())
}

/// A path as a word of a command.
fn quoted(path: &str) -> String {
    let mut quoted = String::from('"');
    for letter in path.chars() {
        match letter {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', letter]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted + "\""
}

/// A text as the value of a key.
fn value(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

/// The menu this copy of Fluxio can be put in.
pub fn desktop_menu(cx: &App) -> Option<DesktopMenu> {
    cx.try_global::<DesktopMenu>().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(entry: &Path) -> Option<String> {
        DesktopEntry::read(&std::fs::read_to_string(entry).unwrap()).program()
    }

    #[test]
    fn the_entry_starts_the_file_whatever_its_name() {
        for path in [
            "/apps/Fluxio-1.0.0-x86_64.AppImage",
            "/home/alice/My Apps/Fluxio (1).AppImage",
            r#"/a "b" $HOME `ls` 100% \n back\slash 'c'/é"#,
            "/two\nlines",
        ] {
            let entry = DesktopEntry::read(&entry_for(Path::new(path)).unwrap());
            assert_eq!(entry.program().as_deref(), Some(path));
            assert_eq!(entry.text("TryExec"), Some(path));
            assert!(entry.text("Exec").unwrap().ends_with("\" %f"), "{path}");
        }
    }

    #[test]
    fn an_app_image_that_changed_place_keeps_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        let [old, new] = ["/old.AppImage", "/new.AppImage"].map(Path::new);
        let [old, new] = [old, new].map(|file| DesktopMenu::new(file, dir.path()));
        new.follow().unwrap();
        assert!(!new.is_installed(), "the user did not ask for it");
        old.install().unwrap();
        new.follow().unwrap();
        assert_eq!(started(&new.entry).as_deref(), Some("/new.AppImage"));
    }

    #[test]
    fn an_entry_changed_by_the_user_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), dir.path());
        menu.install().unwrap();
        let entry = std::fs::read_to_string(&menu.entry).unwrap();
        let changed = entry.replace("Name=Fluxio", "Name=My Git");
        std::fs::write(&menu.entry, &changed).unwrap();
        menu.follow().unwrap();
        assert_eq!(std::fs::read_to_string(&menu.entry).unwrap(), changed);
    }

    #[test]
    fn removing_leaves_nothing_and_can_be_done_twice() {
        let dir = tempfile::tempdir().unwrap();
        let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), dir.path());
        menu.install().unwrap();
        assert!(menu.is_installed() && menu.icon.is_file());
        for _ in 0..2 {
            menu.remove().unwrap();
            assert!(!menu.entry.exists() && !menu.icon.exists());
        }
    }
}
