//! What changes with the system; a test can ask for any of them.

pub mod apps;
pub mod desktop_menu;
pub mod tools;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The systems Fluxio is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Linux,
    Windows,
}

impl System {
    /// The one this program was built for.
    pub const HERE: Self = if cfg!(target_os = "macos") {
        System::Mac
    } else if cfg!(windows) {
        System::Windows
    } else {
        System::Linux
    };

    /// Where Fluxio keeps its settings, for a user with this home folder and these variables.
    pub fn config_dir(self, home: &Path, variable: impl Fn(&str) -> Option<OsString>) -> PathBuf {
        let folder = |name| {
            let value = variable(name).filter(|value| !value.is_empty());
            value.map(PathBuf::from)
        };
        match self {
            System::Mac => home.join("Library/Application Support/Fluxio"),
            System::Linux => folder("XDG_CONFIG_HOME")
                .unwrap_or_else(|| home.join(".config"))
                .join("fluxio"),
            System::Windows => folder("APPDATA")
                .unwrap_or_else(|| home.join("AppData/Roaming"))
                .join("Fluxio"),
        }
    }

    /// A path as the user reads it: `~` is the home folder, except on Windows, which writes it whole.
    pub fn shown_path(self, path: &Path, home: Option<&Path>) -> String {
        let home = home.filter(|_| self != System::Windows);
        match home.and_then(|home| path.strip_prefix(home).ok()) {
            Some(rest) => format!("~/{}", rest.display()),
            None => path.display().to_string(),
        }
    }

    /// What lets GPG ask for a passphrase in a window.
    pub fn pinentry(self) -> &'static str {
        match self {
            System::Mac => "pinentry-mac",
            System::Linux => "pinentry-gnome3",
            System::Windows => "Gpg4win",
        }
    }

    /// The path the user typed, where `~` is the home folder.
    pub fn typed_path(self, text: &str, home: Option<&Path>) -> PathBuf {
        let separators: &[char] = match self {
            System::Windows => &['/', '\\'],
            _ => &['/'],
        };
        let rest = text.strip_prefix('~');
        let rest = rest.filter(|rest| rest.is_empty() || rest.starts_with(separators));
        let path = match (rest, home) {
            (Some(rest), Some(home)) => home.join(rest.trim_start_matches(separators)),
            _ => PathBuf::from(text),
        };
        // Taken apart, it is written again with the separators of this computer.
        path.components().collect()
    }
}

/// The home folder of the user.
pub fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_dir(system: System, variables: &[(&str, &str)]) -> PathBuf {
        system.config_dir(Path::new("/home/alice"), |name| {
            let found = variables.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.into())
        })
    }

    #[test]
    fn settings_are_where_each_system_keeps_them() {
        let home = Path::new("/home/alice");
        for (system, folder) in [
            (System::Mac, "Library/Application Support/Fluxio"),
            (System::Linux, ".config/fluxio"),
            (System::Windows, "AppData/Roaming/Fluxio"),
        ] {
            assert_eq!(config_dir(system, &[]), home.join(folder), "{system:?}");
        }
    }

    const ALL: [System; 3] = [System::Mac, System::Linux, System::Windows];

    #[test]
    fn the_home_folder_is_a_tilde_where_people_write_it_so() {
        let home = Path::new("/home/alice");
        let inside = home.join("work").join("app");
        let full = inside.display().to_string();
        // The separators are the ones of the computer that runs the test.
        let short = ["~/work", "app"].join(std::path::MAIN_SEPARATOR_STR);
        for (system, shown) in [
            (System::Mac, &short),
            (System::Linux, &short),
            (System::Windows, &full),
        ] {
            assert_eq!(system.shown_path(&inside, Some(home)), *shown);
        }
        for system in ALL {
            let elsewhere = Path::new("/srv/app");
            let shown = elsewhere.display().to_string();
            assert_eq!(system.shown_path(elsewhere, Some(home)), shown);
            assert_eq!(system.shown_path(&inside, None), full);
        }
    }

    #[test]
    fn a_tilde_typed_is_the_home_folder_everywhere() {
        let home = Path::new("/home/alice");
        for system in ALL {
            let typed = |text: &str| system.typed_path(text, Some(home));
            assert_eq!(typed("~/work/app"), home.join("work").join("app"));
            assert_eq!(typed("~"), home);
            assert_eq!(typed("/srv/app"), Path::new("/srv/app"));
            // The home of someone else, which only a shell knows.
            assert_eq!(typed("~bob/app"), Path::new("~bob/app"));
            assert_eq!(system.typed_path("~/app", None), Path::new("~/app"));
            let shown = system.shown_path(&home.join("work"), Some(home));
            assert_eq!(typed(&shown), home.join("work"));
        }
        let typed = System::Windows.typed_path(r"~\work", Some(home));
        assert_eq!(typed, home.join("work"));
    }

    #[test]
    fn a_path_is_shown_with_the_separators_of_this_system() {
        let typed = System::HERE.typed_path("/srv//team/app/", None);
        let parts = ["", "srv", "team", "app"].join(std::path::MAIN_SEPARATOR_STR);
        assert_eq!(typed.to_str(), Some(parts.as_str()));
    }

    #[test]
    fn settings_follow_the_variables_of_the_user() {
        let variables = [("XDG_CONFIG_HOME", "/xdg"), ("APPDATA", "/roaming")];
        let xdg = config_dir(System::Linux, &variables);
        assert_eq!(xdg, Path::new("/xdg/fluxio"));
        let roaming = config_dir(System::Windows, &variables);
        assert_eq!(roaming, Path::new("/roaming/Fluxio"));
        let empty = config_dir(System::Linux, &[("XDG_CONFIG_HOME", "")]);
        assert_eq!(empty, Path::new("/home/alice/.config/fluxio"));
    }
}
