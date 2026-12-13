//! Bringing submodules to the commit the parent expects, by hand or after an operation.

use fluxio_core::{SubmoduleState, newly_outdated};
use fluxio_git::actions::GitAction;
use gpui_kit::Context;
use rust_i18n::t;

use super::notifications::SubmoduleOffer;
use super::repo_view::RepoView;
use crate::settings::Settings;

impl RepoView {
    /// Clones what is missing and checks out the expected commits; no path means all of them.
    pub fn update_submodules(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.run_action(GitAction::UpdateSubmodules { paths }, cx);
    }

    /// Copies the URLs of `.gitmodules` to the configuration of the submodules.
    pub fn sync_submodules(&mut self, cx: &mut Context<Self>) {
        self.run_action(GitAction::SyncSubmodules, cx);
    }

    /// Whether a submodule needs `update`: it is not where the parent expects it.
    pub fn submodule_needs_update(&self, path: &str) -> bool {
        let submodules = self.snapshot().map(|s| s.submodules.clone());
        submodules.is_some_and(|list| {
            list.iter()
                .any(|sub| sub.path == path && sub.state() != SubmoduleState::UpToDate)
        })
    }

    /// A submodule never cloned cannot open: offers to initialize it.
    pub(super) fn offer_initialize(&mut self, path: &str, cx: &mut Context<Self>) {
        let title = t!("submodule.not_initialized.title", path = path).into_owned();
        let text = t!("submodule.not_initialized.text").into_owned();
        let offer = SubmoduleOffer::Initialize(path.to_owned());
        self.announce_submodules(title, text, offer, cx);
    }

    /// Once the repository is read again, says which submodules the parent left behind.
    pub(super) fn check_submodules(&mut self, cx: &mut Context<Self>) {
        // During an action the files move under git: the comparison waits for its end.
        if self.is_acting() {
            return;
        }
        let Some(after) = self.snapshot().map(|s| s.submodules.clone()) else {
            return;
        };
        let Some(before) = self.submodules_seen.replace(after.clone()) else {
            return;
        };
        let outdated = newly_outdated(&before, &after);
        if outdated.is_empty() {
            return;
        }
        if !Settings::load(self.settings_dir()).update_submodules_automatically {
            let paths: Vec<String> = outdated.iter().map(|sub| sub.path.clone()).collect();
            let title = match paths.as_slice() {
                [path] => t!("submodule.outdated.one", path = path),
                _ => t!("submodule.outdated.other", count = paths.len()),
            };
            let text = t!("submodule.outdated.text").into_owned();
            let offer = SubmoduleOffer::Update(paths);
            self.announce_submodules(title.into_owned(), text, offer, cx);
            return;
        }
        // Work of the user's own is never moved without being seen.
        let (kept, updated): (Vec<_>, Vec<_>) = outdated.into_iter().partition(|sub| sub.modified);
        if !kept.is_empty() {
            let paths: Vec<&str> = kept.iter().map(|sub| sub.path.as_str()).collect();
            let text = t!("submodule.kept.text", paths = paths.join(", ")).into_owned();
            let offer = SubmoduleOffer::Update(paths.iter().map(|p| p.to_string()).collect());
            self.announce_submodules(t!("submodule.kept.title").into_owned(), text, offer, cx);
        }
        if !updated.is_empty() {
            let paths = updated.iter().map(|sub| sub.path.clone()).collect();
            self.update_submodules(paths, cx);
        }
    }
}
