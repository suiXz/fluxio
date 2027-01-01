use fluxio_app::host::System;
use fluxio_app::i18n::{apply_language, explain_git_problem};
use fluxio_app::settings::Language;
use fluxio_git::actions::GitProblem;
use fluxio_git::hook_run::{FailedHook, HookTrouble};
use fluxio_git::server::Server;
use fluxio_git::signing::SigningProblem;

fn problems() -> Vec<GitProblem> {
    let server = |user: Option<&str>| Server {
        address: "https://example.test/team/a.git".into(),
        user: user.map(str::to_owned),
    };
    let not_allowed = |user, writes| GitProblem::NotAllowed {
        server: server(user),
        writes,
    };
    let left_out = |files: &[&str], missing| GitProblem::LargeFilesLeftOut {
        files: files.iter().map(|file| file.to_string()).collect(),
        missing,
    };
    let not_sent = |can_add| GitProblem::LargeFilesNotSent {
        remote: "origin".into(),
        files: vec![],
        can_add,
    };
    let hook = |why| {
        GitProblem::Hook(Box::new(FailedHook {
            name: "pre-commit".into(),
            file: ".git/hooks/pre-commit".into(),
            code: 1,
            why,
            said: String::new(),
        }))
    };
    vec![
        hook(HookTrouble::MissingProgram),
        hook(HookTrouble::BadFirstLine),
        hook(HookTrouble::WindowsLines),
        hook(HookTrouble::NeedsTerminal),
        GitProblem::InvalidName("a..b".into()),
        GitProblem::HeadMoved,
        GitProblem::FilesNotReceived,
        GitProblem::StashGone,
        GitProblem::ConflictForgotten("a.rs".into()),
        GitProblem::IndexChanged,
        GitProblem::ChangedSince(vec!["a.txt".into()]),
        GitProblem::FilesInTheWay(vec!["a.txt".into()]),
        GitProblem::IntentToAdd(vec!["a.txt".into()]),
        GitProblem::AlreadyThere(vec!["a.txt".into()]),
        GitProblem::DiscardedSince(vec!["a.txt".into()]),
        GitProblem::WrittenMeanwhile,
        GitProblem::PatchUnreadable,
        GitProblem::PatchOverChanges(vec!["a.txt".into()]),
        GitProblem::PatchDoesNotFit,
        GitProblem::PatchOneByOne,
        GitProblem::PatchChangedSince,
        GitProblem::NotForMergeTool,
        GitProblem::PatchInConflict,
        GitProblem::PatchNotText,
        GitProblem::CannotSign(SigningProblem::NoKey(String::new())),
        GitProblem::CannotSign(SigningProblem::NoKey("/keys/a.pub".into())),
        GitProblem::CannotSign(SigningProblem::NoGpg),
        GitProblem::CannotSign(SigningProblem::CannotAsk),
        GitProblem::CannotSign(SigningProblem::GaveUp),
        GitProblem::CannotSign(SigningProblem::Other),
        GitProblem::NoBranch("main".into()),
        GitProblem::ChangesFirst,
        GitProblem::FlowMoved,
        GitProblem::OtherBranch,
        GitProblem::Diverged { has_merges: true },
        GitProblem::MergesAtStake(Default::default()),
        GitProblem::UpstreamGone,
        GitProblem::PushRejected,
        GitProblem::RemoteMoved,
        GitProblem::DeletedMoved,
        GitProblem::BranchOnRemote,
        GitProblem::StagedChanges,
        GitProblem::NothingToMerge,
        GitProblem::ChangedFilesInSeries(vec!["a.txt".into()]),
        GitProblem::MergeInSeries,
        GitProblem::SeriesBlocked,
        GitProblem::AlreadyRepository("/a".into()),
        GitProblem::UnknownHost,
        GitProblem::MissingCredentials,
        GitProblem::LoginRefused(server(None)),
        GitProblem::LoginRefused(Server::default()),
        not_allowed(Some("alice"), true),
        not_allowed(None, true),
        not_allowed(Some("alice"), false),
        not_allowed(None, false),
        GitProblem::NotOnServer(server(Some("alice"))),
        GitProblem::NotOnServer(server(None)),
        GitProblem::Unreachable(server(None)),
        GitProblem::KeyRefused {
            server: server(None),
            by_password: false,
        },
        GitProblem::KeyRefused {
            server: server(None),
            by_password: true,
        },
        GitProblem::KeyChanged(server(None)),
        GitProblem::WrongPassphrase,
        left_out(&["a.psd"], true),
        left_out(&["a.psd", "b.psd"], true),
        left_out(&["a.psd"], false),
        left_out(&["a.psd", "b.psd"], false),
        not_sent(true),
        not_sent(false),
        GitProblem::CannotRun("git".into(), "not found".into()),
    ]
}

/// One test only: the language is global to the process.
#[test]
fn every_refusal_of_git_is_explained_in_english_and_french() {
    apply_language(Language::En);
    let english: Vec<String> = problems().iter().map(explain_git_problem).collect();
    assert_eq!(
        english,
        [
            "A program that this hook calls cannot be found. Install it, or fix the hook.",
            "Git cannot run this hook: its first line names a program that is not there.",
            "Git cannot run this hook: its lines end as on Windows. Save it with LF line endings.",
            "This hook asks a question in a terminal. Fluxio cannot answer it: do this in your terminal.",
            "Git does not accept this name.",
            "Another commit was made in the meantime: nothing was changed.",
            "Old files are needed, and they are still on the server, which cannot be reached.",
            "This stash does not exist any more.",
            "Git no longer has the two versions of a.rs: it cannot go back in conflict.",
            "Files were staged since: undoing would lose that. Nothing was changed.",
            "These files were changed since, or are in the way. Nothing was changed: put them aside, then undo again.",
            "Git would replace these files for good. Nothing was changed: move them first, or start again to see them all.",
            "Git cannot keep these files, added without their content: undoing would be impossible. Nothing was changed: stage or unstage them first.",
            "Files with these names are already here. Nothing was changed: move them first.",
            "The same lines were changed since: bringing the discarded ones back would erase your work.",
            "The file has changed in the meantime. Look at its new diff, then try again.",
            "Git finds no change to apply in it. Nothing was done.",
            "You have uncommitted changes in files of this patch. Commit them or put them in a stash first:",
            "This patch does not match the files here: they are too different. Nothing was changed.",
            "Several commits are in conflict on the same file. Make the commits instead, to resolve them one by one.",
            "Files were changed since the patch was applied: undoing would lose that. Nothing was changed.",
            "One side of this conflict has no text to compare: the file was deleted, or is not a plain file. Resolve it in Fluxio.",
            "Some files are in conflict: resolve them first. Nothing was written.",
            "This patch holds text in another encoding, which copying would spoil. Save it in a file instead.",
            "No key was chosen to sign. Choose one in the settings. Your message and your files are untouched.",
            "The signing key /keys/a.pub cannot be found. Choose another one.",
            "GPG, which signs your commits, cannot be run. Install it, or sign with an SSH key.",
            &format!(
                "GPG could not ask for your passphrase. Install {}, then try again. Your message and your files are untouched.",
                System::HERE.pinentry()
            ),
            "GPG did not get your passphrase: nothing was signed. Your message and your files are untouched.",
            "GPG could not sign. Your message and your files are untouched.",
            "There is no branch named main, here or on a remote.",
            "Some files are changed: commit them or stash them first. Nothing was changed.",
            "Other commits were made since: the branches and the tag stay where they are.",
            "Another branch was checked out in the meantime: nothing was changed.",
            "Your branch and the remote one both have new commits. Your branch was not changed.",
            "A rebase would change your merges. Your branch was not changed.",
            "The upstream does not exist any more on the remote.",
            "The remote branch has commits that yours does not have. Nothing was sent.",
            "The remote branch has commits never seen here. Nothing was sent: fetch to see them first.",
            "It has commits never seen here. Nothing was deleted: fetch first to see them.",
            "Somebody has made this branch again on the server. Nothing was sent.",
            "Staged files would be mixed with the result. Put them aside first.",
            "Nothing to merge: these changes are already here.",
            "The next commits change files that you have changed too. Nothing was done: put them aside first.",
            "One of these commits is a merge: pick or revert it on its own. Nothing was done.",
            "Going on would leave a commit out. Abort takes the whole series back and keeps your files.",
            "This folder is a repository already.",
            "This SSH server is not known to your computer yet. Connect to it once from the terminal to check its key, then try again.",
            "The server asks for a user name and a password, but git did not get them. Try again, or use the SSH address.",
            "example.test refused your user name, or the password or token that goes with it.",
            "The server refused your user name, or the password or token that goes with it.",
            "alice may not write to this repository, or their token does not allow it.",
            "You may not write to this repository, or your token does not allow it.",
            "alice may not read this repository, or their token does not allow it.",
            "You may not read this repository, or your token does not allow it.",
            "example.test does not find this repository. The address is wrong, or alice may not see it.",
            "example.test does not find this repository. The address is wrong, or you may not see it.",
            "example.test does not answer. Check your connection, or the VPN if this server needs one.",
            "example.test accepts none of your SSH keys. Add yours to your account, or create one.",
            "example.test accepted none of your SSH keys, nor a password.",
            "The key of example.test has changed: it is not the one your computer knows. Nothing was sent. The server may have been reinstalled, or somebody pretends to be it. If its administrator confirms the change, run this command, then try again:",
            "This is not the passphrase of the SSH key that signs your commits. Nothing was changed.",
            "a.psd is not on the LFS server. Ask the person who added it to push again.",
            "These files are not on the LFS server. Ask the person who added them to push again.",
            "a.psd could not be downloaded from the LFS server.",
            "These files could not be downloaded from the LFS server.",
            "Your pre-push hook does not call Git LFS: these files were not sent. “Add the Line” makes it call Git LFS, and sends them.",
            "Your pre-push hook does not call Git LFS: these files were not sent. For the next times, add git lfs pre-push to it.",
            "Cannot run git: not found",
        ]
    );
    apply_language(Language::Fr);
    let french: Vec<String> = problems().iter().map(explain_git_problem).collect();
    apply_language(Language::En);
    for (en, fr) in english.iter().zip(&french) {
        // A missing French text falls back to the English one.
        assert_ne!(en, fr, "not translated");
    }
    let last = french.last().unwrap();
    assert!(last.contains("git") && last.contains("not found"));
}
