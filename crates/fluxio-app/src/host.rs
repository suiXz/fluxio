//! What changes with the system; a test can ask for any of them.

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
