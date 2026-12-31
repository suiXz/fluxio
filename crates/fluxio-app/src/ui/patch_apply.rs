//! Applying a patch: what it holds and whether it fits are shown before anything changes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::patch_apply::{Fit, PatchCommit, ReadPatch};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Context, ExternalPaths, PathPromptOptions, SharedString, Task, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::OpenPatch;
use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::marks::Mark;
use super::patch_export::{end, file_line, line, shortened};
use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::skin;
use super::working::files_label;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;

/// Shows a patch, and asks how to apply it.
pub struct ApplyPrompt {
    /// Name of its file.
    name: String,
    state: State,
    /// Make its commits, or only change the files.
    commits: bool,
}

enum State {
    Reading(#[allow(dead_code, reason = "dropped with the window: it stops")] Task<()>),
    Read(ReadPatch),
    /// Why nothing can be done with the file.
    Unreadable(String),
}

impl ApplyPrompt {
    fn read(&self) -> Option<&ReadPatch> {
        match &self.state {
            State::Read(read) => Some(read),
            _ => None,
        }
    }

    fn fit(&self) -> Option<&Fit> {
        let read = self.read()?;
        Some(match self.commits {
            true => &read.as_commits,
            false => &read.as_files,
        })
    }
}

impl RepoView {
    pub(super) fn on_open_patch(
        &mut self,
        _: &OpenPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_patch(window, cx);
    }

    /// Asks for the file of a patch, then shows what it holds.
    pub(super) fn ask_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("patch.apply.choose").into()),
        });
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            let _ = cx.update_window(window, |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.open_patch(file, window, cx));
            });
        })
        .detach();
    }

    /// A file dropped on the window: a patch, or it says that it is not one.
    pub(super) fn on_drop_files(
        &mut self,
        files: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_free = self.prompt.is_none() && self.ask.is_none() && !self.is_acting();
        if let [file] = files.paths()
            && file.is_file()
            && is_free
        {
            self.open_patch(file.clone(), window, cx);
        }
    }

    /// Reads a patch in the background, and shows it.
    pub fn open_patch(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = file.file_name().unwrap_or(file.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let root = self.path().to_path_buf();
        let git = ready_git(cx);
        let stop = Arc::new(StopOnDrop::default());
        let stopped = stop.0.clone();
        let task = cx.background_spawn(async move {
            let (program, env) = git.await?;
            let program = program.path;
            Some(Git { program, env, root }.read_patch(&file, &stopped))
        });
        let reading = cx.spawn(async move |this, cx| {
            let _stop = stop;
            let read = task.await;
            let _ = this.update(cx, |view, cx| {
                let Some(Prompt::Apply(prompt)) = &mut view.prompt else {
                    return;
                };
                prompt.state = match read {
                    Some(Ok(read)) => {
                        let is_refused = matches!(read.as_commits, Fit::Refused(_));
                        prompt.commits = !read.commits.is_empty()
                            && (!is_refused || matches!(read.as_files, Fit::Refused(_)));
                        State::Read(read)
                    }
                    Some(Err(failure)) => State::Unreadable(match &failure.problem {
                        Some(problem) => explain_git_problem(problem),
                        None => failure.message,
                    }),
                    None => State::Unreadable(t!("branch.failed.no_git").into_owned()),
                };
                cx.notify();
            });
        });
        self.prompt = Some(Prompt::Apply(ApplyPrompt {
            name,
            state: State::Reading(reading),
            commits: false,
        }));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    fn choose_patch_way(&mut self, commits: bool, cx: &mut Context<Self>) {
        if let Some(Prompt::Apply(prompt)) = &mut self.prompt {
            prompt.commits = commits;
            cx.notify();
        }
    }

    /// Why the shown patch cannot be applied, when it cannot.
    fn patch_refusal(&self, prompt: &ApplyPrompt) -> Option<String> {
        if self.operation().is_some() {
            return Some(t!("patch.apply.busy").into_owned());
        }
        match prompt.fit()? {
            Fit::Refused(problem) => Some(refusal(problem)),
            _ => None,
        }
    }

    /// What the open window asks for; nothing when it cannot be done.
    fn prompted_patch(&self) -> Option<GitAction> {
        let Some(Prompt::Apply(prompt)) = &self.prompt else {
            return None;
        };
        let read = prompt.read()?;
        if self.is_acting() || self.patch_refusal(prompt).is_some() {
            return None;
        }
        Some(GitAction::ApplyPatch {
            patch: read.text.clone(),
            commits: if prompt.commits {
                read.commits.len()
            } else {
                0
            },
        })
    }

    /// Applies the shown patch; false when another window is open.
    pub(super) fn confirm_patch(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.prompt, Some(Prompt::Apply(_))) {
            return false;
        }
        if let Some(action) = self.prompted_patch() {
            self.close_prompt(cx);
            self.run_action(action, cx);
        }
        true
    }
}

/// Stops git when nobody waits for its answer any more.
#[derive(Default)]
pub(super) struct StopOnDrop(pub(super) Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn refusal(problem: &GitProblem) -> String {
    let said = explain_git_problem(problem);
    match problem {
        GitProblem::PatchOverChanges(files) => match files.as_slice() {
            [file] => format!("{said} {file}."),
            files => format!("{said} {}.", files.join(", ")),
        },
        _ => said,
    }
}

/// Who made the commits of a patch.
fn authors(commits: &[PatchCommit]) -> String {
    let mut names: Vec<&str> = commits.iter().map(|c| c.author.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let who = match names.as_slice() {
        [name] => (*name).to_owned(),
        names => t!("patch.apply.authors", count = names.len()).into_owned(),
    };
    let count = commits.len();
    match count {
        1 => t!("patch.apply.by.one", who = who),
        _ => t!("patch.apply.by.other", count = count, who = who),
    }
    .into_owned()
}

/// The window that shows a patch and asks how to apply it.
pub(super) fn apply_card(
    view: &RepoView,
    prompt: &ApplyPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, success, warning) = (theme.muted_foreground, theme.success, theme.warning);
    let text = |id: &'static str, text: String| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .child(text)
    };
    let read = match &prompt.state {
        State::Unreadable(why) => {
            let why = t!("patch.apply.unreadable", name = prompt.name, why = why);
            return card
                .child(title(t!("patch.apply.not_one")))
                .child(text("patch-note", why.into_owned()).text_color(muted))
                .child(buttons([
                    button(
                        "patch-other",
                        t!("patch.apply.other_file"),
                        Look::Plain,
                        cx,
                        |view, window, cx| {
                            view.close_prompt(cx);
                            view.ask_patch(window, cx);
                        },
                    ),
                    close(t!("branch.close").into(), cx),
                ]))
                .into_any_element();
        }
        State::Reading(_) => None,
        State::Read(read) => Some(read),
    };
    let head = view.head_name();
    let has_commits = read.is_some_and(|read| !read.commits.is_empty());
    let heading = t!("patch.apply.title", name = prompt.name, branch = head);
    let note = match read {
        None => t!("patch.apply.reading").into_owned(),
        Some(read) if has_commits => authors(&read.commits),
        Some(_) => t!("patch.apply.only_files").into_owned(),
    };
    let rows: Vec<AnyElement> = match read {
        None => Vec::new(),
        Some(read) if has_commits => {
            let commits = read.commits.iter().enumerate();
            commits.map(|(i, c)| commit_line(i, c, cx)).collect()
        }
        Some(read) => {
            let files = read.files.iter().enumerate();
            files.map(|(i, file)| file_line(i, file, cx)).collect()
        }
    };
    let count = read.map_or(0, |read| read.commits.len());
    let ways = has_commits.then(|| {
        let make = match count {
            1 => t!("patch.apply.make.one"),
            _ => t!("patch.apply.make.other", count = count),
        };
        let ways = [
            (true, make, t!("patch.apply.make_note")),
            (
                false,
                t!("patch.apply.files_only"),
                t!("patch.apply.files_only_note"),
            ),
        ];
        let ways = ways.map(|(commits, label, hint)| {
            way(commits, prompt.commits == commits, &label, &hint, cx)
        });
        div().children(ways)
    });
    let refused = view.patch_refusal(prompt);
    let state = match (&refused, prompt.fit()) {
        (Some(why), _) => Some((why.clone(), Sign::Alert, warning)),
        (None, Some(Fit::Conflicts(files))) => {
            let place = match files.as_slice() {
                [file] => file.clone(),
                files => files_label(files.len()),
            };
            let said = t!("patch.apply.conflict", place = place).into_owned();
            Some((said, Sign::Alert, warning))
        }
        (None, Some(_)) => Some((t!("patch.apply.clean").into_owned(), Sign::Check, success)),
        (None, None) => None,
    };
    let state = state.map(|(said, mark, color)| {
        div()
            .flex()
            .gap_2()
            .child(div().flex_none().text_color(color).child(mark.leading()))
            .child(text("patch-fit", said).flex_1().min_w_0())
    });
    let look = match view.prompted_patch() {
        Some(_) => Look::Main,
        None => Look::Off,
    };
    card.child(title(heading))
        .child(text("patch-note", note).text_color(muted))
        .child(
            div()
                .id("patch-rows")
                .max_h(zoomed(260.))
                .overflow_y_scroll()
                .children(rows),
        )
        .children(ways)
        .children(state)
        .child(buttons([
            close(t!("branch.cancel").into(), cx),
            button(
                "prompt-confirm",
                t!("patch.apply.apply"),
                look,
                cx,
                |view, _, cx| {
                    view.confirm_patch(cx);
                },
            ),
        ]))
        .into_any_element()
}

fn close(label: SharedString, cx: &mut Context<RepoView>) -> AnyElement {
    button("prompt-cancel", label, Look::Plain, cx, |view, _, cx| {
        view.close_prompt(cx)
    })
}

fn way(
    commits: bool,
    is_chosen: bool,
    label: &str,
    hint: &str,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let (muted, hover) = (cx.theme().muted_foreground, cx.theme().list_hover);
    let mark = Mark::choice(is_chosen);
    div()
        .id(if commits {
            "patch-commits"
        } else {
            "patch-files"
        })
        .test_support()
        .aria_label(format!("{mark} {label}"))
        .flex()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .hover(move |way| way.bg(hover))
        .on_click(cx.listener(move |view, _, _, cx| view.choose_patch_way(commits, cx)))
        .child(div().flex_none().child(mark))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(label.to_owned())
                .child(div().text_xs().text_color(muted).child(hint.to_owned())),
        )
}

fn commit_line(i: usize, commit: &PatchCommit, cx: &App) -> AnyElement {
    let files = files_label(commit.files);
    let counts = format!("{files}, +{} −{}", commit.additions, commit.deletions);
    line(i, format!("{}, {counts}", commit.title), cx)
        .child(shortened(&commit.title))
        .child(end(counts, cx))
        .into_any_element()
}
