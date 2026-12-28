use std::borrow::Cow;

use gpui_kit::assets::{Assets, IconName, icon_assets};
use gpui_kit::{AssetSource, SharedString};

icon_assets!(
    Extra,
    [
        ArrowDownToLine,
        ArrowUpFromLine,
        GitBranch,
        Archive,
        ArchiveRestore,
        Lock,
        KeyRound,
        FolderGit2,
        Boxes,
        Play,
        Tag,
        File,
        Cloud,
        Plus,
        X,
        Laptop,
        Settings,
        Palette,
        LayoutGrid,
        Menu,
        BadgeCheck,
        BadgeX,
        Pin,
        SquareTerminal
    ]
);

macro_rules! drawings {
    ($($set:literal)*: $names:tt) => { &[$(drawings!(@set $set $names)),*] };
    (@set $set:literal [$($name:literal)*]) => {
        &[$((
            concat!("signs/", $set, "/", $name, ".svg"),
            include_bytes!(concat!("../../assets/signs/", $set, "/", $name, ".svg")),
        )),*]
    };
}

/// The signs of each theme, by path.
const SIGNS: &[&[(&str, &[u8])]] = drawings!(
    "lagon" "galet" "recif":
    ["add" "remove" "check" "close" "up" "down" "folded" "unfolded" "swap" "alert" "info" "wand"]
);

/// The icons of GPUI Kit, and the ones it leaves out that the app draws.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        let mut signs = SIGNS.iter().copied().flatten();
        if let Some((_, drawing)) = signs.find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(*drawing)));
        }
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(Extra.list(path)?);
        let signs = SIGNS.iter().copied().flatten().map(|(name, _)| *name);
        paths.extend(
            signs
                .filter(|name| name.starts_with(path))
                .map(SharedString::from),
        );
        Ok(paths)
    }
}

pub const STASH: IconName = IconName::Inbox;
pub const COLUMNS_MENU: IconName = IconName::Settings2;
pub const DISPLAY: IconName = IconName::Settings2;
pub const OPEN_REPO: IconName = IconName::FolderOpen;
pub const PULL: IconName = IconName::ArrowDownToLine;
pub const PUSH: IconName = IconName::ArrowUpFromLine;
pub const FILE: IconName = IconName::File;
pub const SIGNED: IconName = IconName::BadgeCheck;
pub const BAD_SIGNATURE: IconName = IconName::BadgeX;
pub const TERMINAL: IconName = IconName::SquareTerminal;
pub const TAG: IconName = IconName::Tag;
pub const BRANCH: IconName = IconName::GitBranch;
pub const STASH_PUSH: IconName = IconName::Archive;
pub const STASH_POP: IconName = IconName::ArchiveRestore;
pub const MORE: IconName = IconName::ChevronDown;
pub const LOCK: IconName = IconName::Lock;
pub const WORKTREE: IconName = IconName::FolderGit2;
pub const SUBMODULE: IconName = IconName::Boxes;
pub const COMMAND: IconName = IconName::Play;
pub const SEARCH: IconName = IconName::Search;
pub const REMOTE: IconName = IconName::Cloud;
pub const LOCAL: IconName = IconName::Laptop;
pub const CURRENT: IconName = IconName::Check;
pub const FOLDER: IconName = IconName::Folder;
pub const FOLDER_OPEN: IconName = IconName::FolderOpen;
pub const NEW_TAB: IconName = IconName::Plus;
pub const CLOSE: IconName = IconName::X;
pub const GENERAL: IconName = IconName::Settings;
pub const APPEARANCE: IconName = IconName::Palette;
pub const APPS: IconName = IconName::LayoutGrid;
pub const MENU: IconName = IconName::Menu;
/// The branch kept in the first column of the graph.
pub const PINNED: IconName = IconName::Pin;
pub const SHOW: IconName = IconName::Eye;
pub const HIDE: IconName = IconName::EyeOff;
pub const KEY: IconName = IconName::KeyRound;
pub const PROFILES: IconName = IconName::User;
pub const COPY: IconName = IconName::Copy;
pub const FAVORITE: IconName = IconName::StarFill;
/// Makes a repository a favorite.
pub const NOT_FAVORITE: IconName = IconName::Star;
/// Leads out of Fluxio, to a web page.
pub const OUTSIDE: IconName = IconName::ExternalLink;

/// Every icon the app draws; each must be in `AppAssets`.
pub const ALL: [IconName; 36] = [
    PROFILES,
    STASH,
    COLUMNS_MENU,
    OPEN_REPO,
    PULL,
    PUSH,
    BRANCH,
    TAG,
    FILE,
    STASH_PUSH,
    STASH_POP,
    MORE,
    LOCK,
    WORKTREE,
    SUBMODULE,
    COMMAND,
    SEARCH,
    REMOTE,
    LOCAL,
    CURRENT,
    FOLDER,
    FOLDER_OPEN,
    NEW_TAB,
    CLOSE,
    GENERAL,
    APPEARANCE,
    APPS,
    MENU,
    SHOW,
    HIDE,
    COPY,
    KEY,
    OUTSIDE,
    PINNED,
    FAVORITE,
    NOT_FAVORITE,
];
