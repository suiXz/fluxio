use gpui_kit::assets::IconName;

pub const STASH: IconName = IconName::Inbox;
pub const COLUMNS_MENU: IconName = IconName::Settings2;
pub const OPEN_REPO: IconName = IconName::FolderOpen;

/// Every icon the app draws; each must be in GPUI Kit's bundled set.
pub const ALL: [IconName; 3] = [STASH, COLUMNS_MENU, OPEN_REPO];
