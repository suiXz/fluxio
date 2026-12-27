//! Repositories a window makes: clones, from the form to their tab, and empty ones.

use std::path::Path;

use fluxio_git::GixRepository;
use fluxio_git::actions::GitProblem;
use fluxio_git::create::CloneRequest;
use gpui_kit::{Context, Entity, Window, prelude::*};
use rust_i18n::t;

use super::actions::{CloneRepo, NewRepo};
use super::clone_form::{CloneForm, CloneFormEvent};
use super::clone_view::{CloneEvent, CloneView};
use super::file_editor::Then;
use super::init_form::{InitForm, InitFormEvent};
use super::tab_bar::RepoTab;
use super::workspace::{Closing, Workspace, quit, restart};
use crate::host::home;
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
        let parent = last
            .filter(|folder| folder.is_dir())
            .or_else(home)
            .unwrap_or_default();
        let settings = self.settings.clone();
        let form = cx.new(|cx| CloneForm::new(&parent, settings, window, cx));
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
        let parent = request.folder.parent().map(Path::to_path_buf);
        self.change_settings(|settings| settings.clone_folder = parent, cx);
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
            CloneEvent::Done {
                missing,
                left_out,
                sent_all,
            } => {
                self.open_clone(index, missing.clone(), left_out.clone(), window, cx);
                let view = self.tabs.get(index).and_then(|tab| tab.view.clone());
                if let Some(view) = view.filter(|_| *sent_all) {
                    let title = t!("clone.sent_all").into_owned();
                    let text = t!("clone.sent_all_text").into_owned();
                    view.update(cx, |view, cx| view.announce(title, text, cx));
                }
            }
            CloneEvent::Close => self.drop_clone(index, window, cx),
            CloneEvent::Asks => self.on_ask_changed(window, cx),
            CloneEvent::Edit => {
                let request = clone.read(cx).request().clone();
                self.drop_clone(index, window, cx);
                let settings = Settings::load(&self.settings_dir);
                let form = cx.new(|cx| CloneForm::again(&request, settings, window, cx));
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
        left_out: Option<GitProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown_tab() == Some(index);
        let tab = &mut self.tabs[index];
        let clone = tab.clone.take();
        if let Ok(repo) = GixRepository::open(&tab.path) {
            let path = repo.root();
            tab.path = path.clone();
            let request = clone.map(|clone| clone.read(cx).request().clone());
            let choose = request.as_ref().is_some_and(|r| r.without_folders);
            let profile = request.and_then(|request| request.profile);
            // Before it opens: the profile of its folder was seen in the form.
            self.change_settings(|settings| settings.keep_clone_profile(&path, profile), cx);
            let view = self.load_repo(repo, window, cx);
            if choose {
                view.update(cx, |view, cx| view.ask_folders(cx));
            }
            if let Some(why) = missing {
                let title = t!("clone.without_submodules").into_owned();
                view.update(cx, |view, cx| view.show_failure(title, why, cx));
            }
            if let Some(problem) = left_out {
                let title = t!("clone.incomplete").into_owned();
                view.update(cx, |view, cx| view.tell_left_out(title, problem, cx));
            }
            self.tabs[index].view = Some(view);
            self.change_settings(|settings| settings.remember(&path), cx);
        }
        match shown {
            true => self.show_tab(index, window, cx),
            false => {
                self.save_session(cx);
                cx.notify();
            }
        }
    }

    /// Removes the tab of a clone that has ended; the window stays, even without any tab.
    fn drop_clone(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown_tab() == Some(index);
        self.remove_tab(index, cx);
        if self.tabs.is_empty() {
            self.show_welcome(window, cx);
        } else if shown {
            self.show_tab(self.active, window, cx);
        }
        cx.notify();
    }

    /// Whether the tab may close; one that still clones asks before, and one with a text that is not
    /// saved or a command that runs, which then goes on with `closing`.
    pub(super) fn may_close_tab(
        &mut self,
        index: usize,
        closing: Closing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(view) = self.tabs.get(index).and_then(|tab| tab.view.clone())
            && (view.read(cx).edit_unsaved() || view.read(cx).runs_a_command(cx))
        {
            self.show_tab(index, window, cx);
            let this = cx.entity().downgrade();
            let then: Then = Box::new(move |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    let _ = this.update(cx, |workspace, cx| workspace.close(closing, window, cx));
                });
            });
            view.update(cx, |view, cx| match view.edit_unsaved() {
                true => {
                    view.may_leave_edit(Some(then), cx);
                }
                false => view.ask_stop_commands(then, cx),
            });
            return false;
        }
        let clone = self.tabs.get(index).and_then(|tab| tab.clone.clone());
        let Some(clone) = clone.filter(|clone| clone.read(cx).is_running()) else {
            return true;
        };
        self.show_tab(index, window, cx);
        clone.update(cx, |clone, cx| clone.ask_stop(cx));
        false
    }

    /// Whether the window may close; the first tab that would lose something asks before.
    pub(super) fn may_close(
        &mut self,
        closing: Closing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        (0..self.tabs.len()).all(|index| self.may_close_tab(index, closing.clone(), window, cx))
    }

    /// Whether the system may close the window.
    pub fn may_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.may_close(Closing::Window, window, cx)
    }

    /// Closes what was asked for, unless something would be lost.
    pub(super) fn close(&mut self, closing: Closing, window: &mut Window, cx: &mut Context<Self>) {
        if let Closing::Tab(path) = &closing {
            return self.close_repo(path, window, cx);
        }
        if !self.may_close(closing.clone(), window, cx) {
            return;
        }
        match closing {
            Closing::App => cx.defer(quit),
            Closing::Restart => cx.defer(restart),
            Closing::Tab(_) | Closing::Window => window.remove_window(),
        }
    }
}
