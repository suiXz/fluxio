//! Repositories a window makes: clones, from the form to their tab, and empty ones.

use std::path::{Path, PathBuf};

use fluxio_git::GixRepository;
use fluxio_git::create::CloneRequest;
use gpui_kit::{Context, Entity, Window, prelude::*};
use rust_i18n::t;

use super::actions::{CloneRepo, NewRepo};
use super::clone_form::{CloneForm, CloneFormEvent};
use super::clone_view::{CloneEvent, CloneView};
use super::init_form::{InitForm, InitFormEvent};
use super::tab_bar::RepoTab;
use super::workspace::Workspace;
use crate::settings::Settings;

impl Workspace {
    pub(super) fn on_clone_repo(
        &mut self,
        _: &CloneRepo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_clone(window, cx);
    }

    /// Asks what to clone, in the folder of the last clone.
    pub fn ask_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_some() || self.dialog.is_some() {
            return;
        }
        self.settings = Settings::load(&self.settings_dir);
        let last = self.settings.clone_folder.clone();
        let parent = last.filter(|folder| folder.is_dir()).unwrap_or_else(home);
        let form = cx.new(|cx| CloneForm::new(&parent, window, cx));
        self.show_clone_form(form, window, cx);
    }

    fn show_clone_form(
        &mut self,
        form: Entity<CloneForm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answers = cx.subscribe_in(
            &form,
            window,
            |workspace, _, event: &CloneFormEvent, window, cx| {
                workspace.dialog = None;
                match event {
                    CloneFormEvent::Cancelled => workspace.take_keyboard(window, cx),
                    CloneFormEvent::Confirmed(request) => {
                        workspace.start_clone(request.clone(), window, cx)
                    }
                }
                cx.notify();
            },
        );
        self.palette = None;
        self.dialog = Some((form.into(), answers));
        cx.notify();
    }

    pub(super) fn on_new_repo(&mut self, _: &NewRepo, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_new_repo(None, window, cx);
    }

    /// Asks where to start an empty repository, `folder` being proposed.
    pub fn ask_new_repo(
        &mut self,
        folder: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.setup.is_some() || self.dialog.is_some() {
            return;
        }
        let form = cx.new(|cx| InitForm::new(folder, window, cx));
        let answers = cx.subscribe_in(
            &form,
            window,
            |workspace, _, event: &InitFormEvent, window, cx| {
                workspace.dialog = None;
                match event {
                    InitFormEvent::Cancelled => workspace.take_keyboard(window, cx),
                    InitFormEvent::Ready(folder) => workspace.open_recent(folder, window, cx),
                }
                cx.notify();
            },
        );
        self.palette = None;
        self.dialog = Some((form.into(), answers));
        cx.notify();
    }

    /// Clones in a new tab.
    pub fn start_clone(
        &mut self,
        request: CloneRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings = Settings::load(&self.settings_dir);
        self.settings.clone_folder = request.folder.parent().map(Path::to_path_buf);
        let _ = self.settings.save(&self.settings_dir);
        let path = request.folder.clone();
        let clone = cx.new(|cx| CloneView::new(request, cx));
        cx.observe(&clone, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&clone, window, Self::on_clone_event)
            .detach();
        self.tabs.push(RepoTab {
            path,
            view: None,
            clone: Some(clone),
        });
        self.show_tab(self.tabs.len() - 1, window, cx);
    }

    fn on_clone_event(
        &mut self,
        clone: &Entity<CloneView>,
        event: &CloneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.clone_tab(clone) else {
            return;
        };
        match event {
            CloneEvent::Done { missing } => self.open_clone(index, missing.clone(), window, cx),
            CloneEvent::Close => self.drop_clone(index, window, cx),
            CloneEvent::Edit => {
                let request = clone.read(cx).request().clone();
                self.drop_clone(index, window, cx);
                let form = cx.new(|cx| CloneForm::again(&request, window, cx));
                self.show_clone_form(form, window, cx);
            }
        }
    }

    fn clone_tab(&self, clone: &Entity<CloneView>) -> Option<usize> {
        let same = |tab: &RepoTab| tab.clone.as_ref() == Some(clone);
        self.tabs.iter().position(same)
    }

    /// Turns the tab of a clone into the one of its repository, without bringing it to the front.
    fn open_clone(
        &mut self,
        index: usize,
        missing: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown_tab() == Some(index);
        let tab = &mut self.tabs[index];
        tab.clone = None;
        if let Ok(repo) = GixRepository::open(&tab.path) {
            let path = repo.root();
            tab.path = path.clone();
            let view = self.load_repo(repo, window, cx);
            if let Some(why) = missing {
                let title = t!("clone.without_submodules").into_owned();
                view.update(cx, |view, cx| view.show_failure(title, why, cx));
            }
            self.tabs[index].view = Some(view);
            self.settings = Settings::load(&self.settings_dir);
            self.settings.remember(&path);
            let _ = self.settings.save(&self.settings_dir);
        }
        match shown {
            true => self.show_tab(index, window, cx),
            false => {
                self.save_session();
                cx.notify();
            }
        }
    }

    /// Removes the tab of a clone that has ended; the window stays, even without any tab.
    fn drop_clone(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown_tab() == Some(index);
        self.remove_tab(index);
        if self.tabs.is_empty() {
            self.show_welcome(window, cx);
        } else if shown {
            self.show_tab(self.active, window, cx);
        }
        cx.notify();
    }

    /// Whether the tab may close; one that still clones asks before.
    pub(super) fn may_close_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let clone = self.tabs.get(index).and_then(|tab| tab.clone.clone());
        let Some(clone) = clone.filter(|clone| clone.read(cx).is_running()) else {
            return true;
        };
        self.show_tab(index, window, cx);
        clone.update(cx, |clone, cx| clone.ask_stop(cx));
        false
    }

    /// Whether the window may close; the first clone under way asks before.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        (0..self.tabs.len()).all(|index| self.may_close_tab(index, window, cx))
    }
}

/// The home folder of the user.
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}
