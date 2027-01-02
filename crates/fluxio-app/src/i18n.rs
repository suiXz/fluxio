//! Current interface language, shared with GPUI Kit's own texts.

use std::borrow::Cow;
use std::path::Path;

use fluxio_core::ReadError;
use fluxio_git::OpenError;
use fluxio_git::actions::GitProblem;
use fluxio_git::hook_run::HookTrouble;
use fluxio_git::server::Server;
use fluxio_git::signing::SigningProblem;
use gpui_kit::component::input::{Copy, Cut, InputState, Paste, SelectAll};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Entity, Window};
use rust_i18n::t;

use crate::host::{self, System};
use crate::settings::{Language, Settings, change_settings, settings_dir};
use crate::ui::actions::install_menus;

pub fn apply_language(language: Language) {
    rust_i18n::set_locale(language.code());
}

pub fn current_language() -> Language {
    Language::from_code(&rust_i18n::locale()).unwrap_or_default()
}

/// Applies the language saved in `settings_dir`, English when there is none.
pub fn apply_saved_language(settings_dir: &Path) -> Language {
    let language = Settings::load(settings_dir).language;
    apply_language(language);
    language
}

/// Saves `language` then shows it at once: menus and every open window.
pub fn change_language(language: Language, cx: &mut App) {
    let dir = settings_dir(cx);
    change_settings(&dir, |settings| settings.language = language, cx);
    apply_language(language);
    install_menus(cx);
    cx.refresh_windows();
}

/// What an error of the reading says, in the current language.
pub fn explain_read_error(error: &ReadError) -> String {
    match error {
        ReadError::CommitNotFound(id) => t!("error.commit_not_found", sha = id.short()),
        ReadError::FileNotInCommit { path, commit } => {
            t!(
                "error.file_not_in_commit",
                path = path,
                sha = commit.short()
            )
        }
        ReadError::FileUnchanged(_) | ReadError::FileChanged(_) => t!("lines.changed"),
        ReadError::NotSplittable(_) => t!("lines.whole_only"),
        ReadError::NotInConflict(path) => t!("conflict.resolved_elsewhere", path = path),
        ReadError::MergeInRange(id) => t!("error.merge_in_range", sha = id.short()),
        ReadError::NotAncestor(id) => t!("error.not_ancestor", sha = id.short()),
        ReadError::NotReceived { why, .. } => t!("error.not_received", why = why),
        ReadError::Backend(cause) => t!("error.read", error = cause),
    }
    .into_owned()
}

pub fn explain_open_error(error: &OpenError) -> String {
    match error {
        OpenError::NotARepository(path) => {
            t!("error.not_a_repository", path = path.display()).into_owned()
        }
        OpenError::Other(cause) => t!("error.read", error = cause).into_owned(),
    }
}

/// What Fluxio refuses to do, in the current language.
pub fn explain_git_problem(problem: &GitProblem) -> String {
    match problem {
        GitProblem::Hook(hook) => match hook.why {
            // Its own words say why.
            HookTrouble::Refused | HookTrouble::Stopped => return String::new(),
            HookTrouble::MissingProgram => t!("hook.why.missing_program"),
            HookTrouble::BadFirstLine => t!("hook.why.first_line"),
            HookTrouble::WindowsLines => t!("hook.why.windows_lines"),
            HookTrouble::NeedsTerminal => t!("hook.why.terminal"),
        },
        GitProblem::InvalidName(_) => t!("branch.invalid_name"),
        GitProblem::HeadMoved => t!("commit.amend.head_moved"),
        GitProblem::StashGone => t!("stash.gone"),
        GitProblem::ConflictForgotten(path) => t!("conflict.forgotten", path = path),
        GitProblem::ChangedHere(_) => t!("version.changed"),
        GitProblem::NotInCommit(_) => t!("version.not_in_commit"),
        GitProblem::AlreadyThere(_) => t!("stash.take.already_there"),
        GitProblem::NameTaken(_) => t!("version.name_taken"),
        GitProblem::PatchUnreadable => t!("patch.problem.unreadable"),
        GitProblem::PatchOverChanges(_) => t!("patch.problem.over_changes"),
        GitProblem::PatchDoesNotFit => t!("patch.problem.does_not_fit"),
        GitProblem::PatchOneByOne => t!("patch.problem.one_by_one"),
        GitProblem::PatchChangedSince => t!("patch.problem.changed_since"),
        GitProblem::NotForMergeTool => t!("outside.not_for_tool"),
        GitProblem::PatchInConflict => t!("patch.export.in_conflict"),
        GitProblem::PatchNotText => t!("patch.export.not_text"),
        GitProblem::NothingToStash => t!("stash.files.nothing"),
        GitProblem::CannotStash(_) => t!("stash.files.refused"),
        GitProblem::StashedButStaged => t!("stash.files.still_staged"),
        GitProblem::NoBranch(name) => t!("flow.prepare.no_branch", name = name),
        GitProblem::ChangesFirst => t!("flow.finish.changes"),
        GitProblem::FlowMoved => t!("flow.finish.moved"),
        GitProblem::OtherBranch => t!("pull.other_branch"),
        GitProblem::Diverged { .. } => t!("pull.diverged"),
        GitProblem::MergesAtStake(_) => t!("pull.merges.stopped"),
        GitProblem::UpstreamGone => t!("pull.upstream_gone"),
        GitProblem::FilesNotReceived => t!("on_demand.action_failed"),
        GitProblem::LocalChanges => t!("pull.local_changes"),
        GitProblem::PushRejected => t!("push.rejected"),
        GitProblem::RemoteMoved => t!("push.force.moved"),
        GitProblem::DeletedMoved => t!("branch.remote.moved"),
        GitProblem::BranchOnRemote => t!("branch.remote.exists"),
        GitProblem::ChangedSince(_) => t!("undo.changed_since"),
        GitProblem::DiscardedSince(_) => t!("discard.changed_since"),
        GitProblem::WrittenMeanwhile => t!("lines.changed"),
        GitProblem::FilesInTheWay(_) => t!("reset.in_the_way"),
        GitProblem::IntentToAdd(_) => t!("reset.intent_to_add"),
        GitProblem::IndexChanged => t!("undo.index_changed"),
        GitProblem::StagedChanges => t!("pick.staged"),
        GitProblem::ChangedFilesInSeries(_) => t!("pick.series.changed_files"),
        GitProblem::MergeInSeries => t!("pick.series.merge"),
        GitProblem::SeriesBlocked => t!("pick.series.blocked"),
        GitProblem::NothingToMerge => t!("merge.nothing"),
        GitProblem::CannotFastForward => t!("merge.diverged"),
        GitProblem::InvalidPlan => t!("rebase.invalid_plan"),
        GitProblem::CannotSign(problem) => match problem {
            SigningProblem::NoKey(key) if key.is_empty() => t!("signing.failed.no_key"),
            SigningProblem::NoKey(key) => {
                let key = System::HERE.shown_path(Path::new(key), host::home().as_deref());
                t!("signing.failed.key_gone", key = key)
            }
            SigningProblem::NoGpg => t!("signing.failed.no_gpg"),
            SigningProblem::CannotAsk => {
                t!(
                    "signing.failed.cannot_ask",
                    pinentry = System::HERE.pinentry()
                )
            }
            SigningProblem::GaveUp => t!("signing.failed.gave_up"),
            SigningProblem::Other => t!("signing.failed.other"),
        },
        GitProblem::TagExists => t!("tag.exists"),
        GitProblem::TagMoved => t!("tag.moved"),
        GitProblem::TagExistsOnRemote => t!("tag.exists_on_remote"),
        GitProblem::RelativePath(_) => t!("worktree.relative_path"),
        GitProblem::BranchInOtherWorktree(path) => {
            t!("worktree.branch_elsewhere", path = path.display())
        }
        GitProblem::FolderNotEmpty(_) => t!("worktree.folder_not_empty"),
        GitProblem::WorktreeDirty => t!("worktree.dirty"),
        GitProblem::WorktreeLocked(_) => t!("worktree.locked"),
        GitProblem::NoSuchWorktree(_) => t!("worktree.not_found"),
        GitProblem::OutsideRepository(_) => t!("submodule.outside"),
        GitProblem::LargeFilesLeftOut { files, missing } => match (&files[..], missing) {
            ([file], true) => t!("lfs.missing.one", name = file),
            (_, true) => t!("lfs.missing.other"),
            ([file], false) => t!("lfs.not_received.one", name = file),
            (_, false) => t!("lfs.not_received.other"),
        },
        GitProblem::LargeFilesNotSent { can_add, .. } => match can_add {
            true => t!("lfs.not_sent.can_add"),
            false => t!("lfs.not_sent.by_hand"),
        },
        GitProblem::EmptyUrl => t!("submodule.empty_url"),
        GitProblem::SubmoduleDirty(_) => t!("submodule.dirty"),
        GitProblem::AlreadyRepository(_) => t!("create.already_repository"),
        GitProblem::UnknownHost => t!("clone.unknown_host"),
        GitProblem::MissingCredentials => t!("clone.missing_credentials"),
        GitProblem::LoginRefused(server) => {
            t!("server.login_refused", server = server_name(server))
        }
        GitProblem::NotAllowed { server, writes } => match (writes, &server.user) {
            (true, Some(user)) => t!("server.may_not_write.user", user = user),
            (true, None) => t!("server.may_not_write.you"),
            (false, Some(user)) => t!("server.may_not_read.user", user = user),
            (false, None) => t!("server.may_not_read.you"),
        },
        GitProblem::NotOnServer(server) => {
            let name = server_name(server);
            match &server.user {
                Some(user) => t!("server.not_found.user", server = name, user = user),
                None => t!("server.not_found.you", server = name),
            }
        }
        GitProblem::Unreachable(server) => t!("server.unreachable", server = server_name(server)),
        GitProblem::KeyRefused {
            server,
            by_password,
        } => match by_password {
            true => t!(
                "server.key_or_password_refused",
                server = server_name(server)
            ),
            false => t!("server.key_refused", server = server_name(server)),
        },
        GitProblem::KeyChanged(server) => t!("server.key_changed", server = server_name(server)),
        GitProblem::WrongPassphrase => t!("server.wrong_passphrase"),
        GitProblem::CannotRun(program, cause) => {
            t!("error.cannot_run", program = program, error = cause)
        }
    }
    .into_owned()
}

/// Git LFS does not always name it.
fn server_name(server: &Server) -> Cow<'_, str> {
    match server.name() {
        "" => t!("server.unknown"),
        name => name.into(),
    }
}

/// Right-click menu of the text fields: GPUI Kit has its own, but not in every language.
pub fn edit_menu(menu: NativeMenu, _: &mut Window, _: &mut App) -> NativeMenu {
    menu.menu(t!("edit_menu.cut"), Box::new(Cut))
        .menu(t!("edit_menu.copy"), Box::new(Copy))
        .menu(t!("edit_menu.paste"), Box::new(Paste))
        .separator()
        .menu(t!("edit_menu.select_all"), Box::new(SelectAll))
}

/// The same for a text that is only read.
pub fn copy_menu(menu: NativeMenu) -> NativeMenu {
    menu.menu(t!("edit_menu.copy"), Box::new(Copy))
        .menu(t!("edit_menu.select_all"), Box::new(SelectAll))
}

/// Keeps an input's placeholder in the current language; touches it only when the text changes.
pub fn sync_placeholder(input: &Entity<InputState>, key: &str, window: &mut Window, cx: &mut App) {
    let text = t!(key);
    if input.read(cx).presentation().placeholder().as_ref() != text.as_ref() {
        input.update(cx, |input, cx| {
            input.set_placeholder(text.into_owned(), window, cx)
        });
    }
}
