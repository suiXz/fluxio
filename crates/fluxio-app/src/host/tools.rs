//! The applications that show a diff or a conflict, where each system has them.

use std::path::PathBuf;

use fluxio_git::external_tools::{Tool, ToolKind};

use super::System;
use super::apps::AppPlaces;

/// An application that git knows how to start.
struct Known {
    /// What the user reads.
    name: &'static str,
    /// What git calls it.
    key: &'static str,
    /// Git cannot show it a diff, or cannot give it a conflict.
    only: Option<ToolKind>,
    mac: &'static [&'static str],
    linux: &'static [&'static str],
    windows: &'static [&'static str],
}

const KNOWN: [Known; 8] = [
    Known {
        name: "FileMerge",
        key: "opendiff",
        only: None,
        // The one in `/usr/bin` is there without Xcode too, and only says that it is missing.
        mac: &["Xcode.app/Contents/Developer/usr/bin/opendiff"],
        linux: &[],
        windows: &[],
    },
    Known {
        name: "Meld",
        key: "meld",
        only: None,
        mac: &["Meld.app/Contents/MacOS/Meld"],
        linux: &["meld"],
        windows: &["Meld/Meld.exe"],
    },
    Known {
        name: "WinMerge",
        key: "winmerge",
        only: None,
        mac: &[],
        linux: &[],
        windows: &["WinMerge/WinMergeU.exe"],
    },
    Known {
        name: "Beyond Compare",
        key: "bc",
        only: None,
        mac: &["Beyond Compare.app/Contents/MacOS/bcomp"],
        linux: &["bcompare"],
        windows: &["Beyond Compare 5/BComp.exe", "Beyond Compare 4/BComp.exe"],
    },
    Known {
        name: "KDiff3",
        key: "kdiff3",
        only: None,
        mac: &["kdiff3.app/Contents/MacOS/kdiff3"],
        linux: &["kdiff3"],
        windows: &["KDiff3/bin/kdiff3.exe", "KDiff3/kdiff3.exe"],
    },
    Known {
        name: "P4Merge",
        key: "p4merge",
        only: None,
        mac: &["p4merge.app/Contents/MacOS/p4merge"],
        linux: &["p4merge"],
        windows: &["Perforce/p4merge.exe"],
    },
    Known {
        name: "Kompare",
        key: "kompare",
        only: Some(ToolKind::Diff),
        mac: &[],
        linux: &["kompare"],
        windows: &[],
    },
    Known {
        name: "Sublime Merge",
        key: "smerge",
        only: Some(ToolKind::Merge),
        mac: &["Sublime Merge.app/Contents/SharedSupport/bin/smerge"],
        linux: &["smerge"],
        windows: &["Sublime Merge/smerge.exe"],
    },
];

/// The name the user knows, of a tool named as git does.
pub fn shown_name(key: &str) -> &str {
    let known = KNOWN.iter().find(|known| known.key == key);
    known.map_or(key, |known| known.name)
}

/// The tools of this kind installed there.
pub fn find(places: &AppPlaces, kind: ToolKind) -> Vec<Tool> {
    let known = KNOWN.iter();
    let known = known.filter(|known| known.only.is_none_or(|only| only == kind));
    let found = known.filter_map(|known| {
        Some(Tool {
            key: known.key.to_owned(),
            program: Some(place(places, known)?),
        })
    });
    found.collect()
}

fn place(places: &AppPlaces, known: &Known) -> Option<PathBuf> {
    let usual = |names: &[&str], folders: &[PathBuf]| {
        let all = names
            .iter()
            .flat_map(|name| folders.iter().map(move |folder| folder.join(name)));
        all.into_iter().find(|path| path.is_file())
    };
    match places.system {
        System::Mac => usual(known.mac, &places.folders),
        System::Linux => usual(known.linux, &places.programs),
        System::Windows => usual(known.windows, &places.folders).or_else(|| {
            // In the folder the user wanted, only its own files have the same names.
            let inside = known.windows.iter().filter_map(|name| name.split_once('/'));
            let inside: Vec<_> = inside.map(|(_, file)| file).collect();
            usual(&inside, &places.programs)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys of the tools found with these files in the folder of the applications.
    fn found(system: System, files: &[&str], kind: ToolKind) -> Vec<String> {
        let place = tempfile::tempdir().unwrap();
        for file in files {
            let path = place.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let places = AppPlaces {
            system,
            folders: vec![place.path().join("apps")],
            programs: vec![place.path().join("bin")],
        };
        let tools = find(&places, kind).into_iter();
        let tools = tools.inspect(|tool| assert!(tool.program.as_ref().unwrap().is_file()));
        tools.map(|tool| tool.key).collect()
    }

    #[test]
    fn each_system_has_its_tools() {
        let mac = [
            "apps/Meld.app/Contents/MacOS/Meld",
            "apps/Xcode.app/Contents/Developer/usr/bin/opendiff",
            "apps/Sublime Merge.app/Contents/SharedSupport/bin/smerge",
        ];
        assert_eq!(
            found(System::Mac, &mac, ToolKind::Diff),
            ["opendiff", "meld"]
        );
        let merges = ["opendiff", "meld", "smerge"];
        assert_eq!(found(System::Mac, &mac, ToolKind::Merge), merges);
        let linux = ["bin/meld", "bin/kompare"];
        assert_eq!(
            found(System::Linux, &linux, ToolKind::Diff),
            ["meld", "kompare"]
        );
        assert_eq!(found(System::Linux, &linux, ToolKind::Merge), ["meld"]);
        // The second one is where the user wanted it.
        let windows = ["apps/WinMerge/WinMergeU.exe", "bin/Meld.exe"];
        let both = ["meld", "winmerge"];
        assert_eq!(found(System::Windows, &windows, ToolKind::Diff), both);
        assert!(found(System::Windows, &[], ToolKind::Diff).is_empty());
    }
}
