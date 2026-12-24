use fluxio_app::i18n::{apply_language, explain_git_problem};
use fluxio_app::settings::Language;
use fluxio_git::actions::GitProblem;

fn problems() -> Vec<GitProblem> {
    vec![
        GitProblem::InvalidName("a..b".into()),
        GitProblem::HeadMoved,
        GitProblem::StashGone,
        GitProblem::IndexChanged,
        GitProblem::ChangedSince(vec!["a.txt".into()]),
        GitProblem::FilesInTheWay(vec!["a.txt".into()]),
        GitProblem::IntentToAdd(vec!["a.txt".into()]),
        GitProblem::OtherBranch,
        GitProblem::Diverged,
        GitProblem::UpstreamGone,
        GitProblem::PushRejected,
        GitProblem::RemoteMoved,
        GitProblem::StagedChanges,
        GitProblem::ChangedFilesInSeries(vec!["a.txt".into()]),
        GitProblem::MergeInSeries,
        GitProblem::SeriesBlocked,
        GitProblem::AlreadyRepository("/a".into()),
        GitProblem::UnknownHost,
        GitProblem::MissingCredentials,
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
            "Git does not accept this name.",
            "Another commit was made in the meantime: nothing was changed.",
            "This stash does not exist any more.",
            "Files were staged since: undoing would lose that. Nothing was changed.",
            "These files were changed since, or are in the way. Nothing was changed: put them aside, then undo again.",
            "Git would replace these files for good. Nothing was changed: move them first, or start again to see them all.",
            "Git cannot keep these files, added without their content: undoing would be impossible. Nothing was changed: stage or unstage them first.",
            "Another branch was checked out in the meantime: nothing was changed.",
            "Your branch and the remote one both have new commits. Your branch was not changed.",
            "The followed branch does not exist any more on the remote.",
            "The remote branch has commits that yours does not have. Nothing was sent.",
            "The remote branch has commits never seen here. Nothing was sent: fetch to see them first.",
            "Staged files would be mixed with the result. Put them aside first.",
            "The next commits change files that you have changed too. Nothing was done: put them aside first.",
            "One of these commits is a merge: pick or revert it on its own. Nothing was done.",
            "Going on would leave a commit out. Abort takes the whole series back and keeps your files.",
            "This folder is a repository already.",
            "This SSH server is not known to your computer yet. Connect to it once from the terminal to check its key, then try again.",
            "The server asks for a user name and a password. Save them with the credential helper of git, or use the SSH address.",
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
    assert!(french[19].contains("git") && french[19].contains("not found"));
}
