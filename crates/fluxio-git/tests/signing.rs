//! Signing commits: the settings of git, and what is said when a signature cannot be made.

use std::path::{Path, PathBuf};
use std::process::Command;

use fluxio_core::{CommitId, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::identity::UserConfig;
use fluxio_git::programs::TerminalEnv;
use fluxio_git::signature::{Checked, Verdict};
use fluxio_git::signing::{Signing, SigningKind, SigningProblem};
use fluxio_testkit::{git, slashed};

struct Fixture {
    dir: tempfile::TempDir,
    /// The settings of a user who is not the one of this computer.
    config: PathBuf,
    git: UserConfig,
}

fn user(config: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config");
    let identity = "[user]\n\tname = Alice Martin\n\temail = alice@example.com\n";
    std::fs::write(&file, format!("{identity}{config}")).unwrap();
    let script = format!(
        "unset GIT_CONFIG_COUNT\nGIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL='{}' exec git \"$@\"",
        slashed(&file)
    );
    let program = fluxio_testkit::program(&dir.path().join("git-for-tests"), &script);
    let env = TerminalEnv::default();
    Fixture {
        git: UserConfig { program, env },
        config: file,
        dir,
    }
}

impl Fixture {
    fn repo(&self) -> PathBuf {
        let repo = self.dir.path().join("repo");
        if !repo.exists() {
            std::fs::create_dir(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
        }
        std::fs::write(repo.join("a.txt"), "a\n").unwrap();
        git(&repo, &["add", "-A"]);
        repo
    }

    fn run(&self, action: &GitAction, unsigned: bool) -> Result<(), Option<GitProblem>> {
        let mut env = self.git.env.clone();
        env.unsigned = unsigned;
        let git = Git {
            program: self.git.program.clone(),
            env,
            root: self.repo(),
        };
        git.run(action).map_err(|failure| failure.problem)
    }

    fn key(&self) -> PathBuf {
        let key = self.dir.path().join("id_test");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "alice", "-f"])
            .arg(&key)
            .status();
        assert!(made.unwrap().success());
        key
    }
}

fn commit() -> GitAction {
    GitAction::Commit {
        message: "first".into(),
    }
}

/// Whether the object `name` holds a signature.
fn is_signed(repo: &Path, name: &str) -> bool {
    git(repo, &["cat-file", "-p", name]).contains("BEGIN SSH SIGNATURE")
}

#[test]
fn nothing_is_signed_until_it_is_asked() {
    let user = user("[user]\n\tsigningKey = ABCD\n");
    let signing = user.git.signing();
    assert_eq!((signing.kind, signing.tags), (None, false));
    let before = std::fs::read_to_string(&user.config).unwrap();
    user.git.set_signing(&signing).unwrap();
    assert_eq!(std::fs::read_to_string(&user.config).unwrap(), before);
}

#[test]
fn what_is_chosen_is_read_again() {
    let user = user("[tag]\n\tgpgSign = true\n");
    let mut signing = Signing {
        kind: Some(SigningKind::Ssh),
        key: "~/.ssh/id_ed25519.pub".into(),
        tags: true,
    };
    user.git.set_signing(&signing).unwrap();
    assert_eq!(user.git.signing(), signing);
    signing.kind = Some(SigningKind::Gpg);
    signing.key = "ABCD".into();
    user.git.set_signing(&signing).unwrap();
    assert_eq!(user.git.signing(), signing);
    signing.tags = false;
    user.git.set_signing(&signing).unwrap();
    assert_eq!(user.git.signing(), signing);
    // The key is kept for the next time.
    signing.kind = None;
    user.git.set_signing(&signing).unwrap();
    assert_eq!(user.git.signing(), signing);
}

#[test]
fn an_ssh_key_signs_commits_and_annotated_tags_only() {
    let user = user("");
    let key = user.key();
    user.git
        .set_signing(&Signing {
            kind: Some(SigningKind::Ssh),
            key: format!("{}.pub", slashed(&key)),
            tags: true,
        })
        .unwrap();
    user.run(&commit(), false).unwrap();
    let repo = user.repo();
    assert!(is_signed(&repo, "HEAD"));
    let at = CommitId::new(git(&repo, &["rev-parse", "HEAD"]).trim());
    let tag = |name: &str, message: Option<&str>| GitAction::CreateTag {
        name: name.into(),
        at: at.clone(),
        message: message.map(str::to_owned),
    };
    user.run(&tag("full", Some("one")), false).unwrap();
    user.run(&tag("light", None), false).unwrap();
    assert!(is_signed(&repo, "full"));
    assert_eq!(git(&repo, &["cat-file", "-t", "light"]).trim(), "commit");
    user.run(&tag("plain", Some("two")), true).unwrap();
    assert!(!is_signed(&repo, "plain"));
}

#[test]
fn a_key_that_is_gone_is_named_and_the_commit_can_do_without() {
    let user = user("");
    let key = user.key();
    let gone = format!("{}.pub", slashed(&key));
    user.git
        .set_signing(&Signing {
            kind: Some(SigningKind::Ssh),
            key: gone.clone(),
            tags: false,
        })
        .unwrap();
    std::fs::remove_file(&gone).unwrap();
    let problem = GitProblem::CannotSign(SigningProblem::NoKey(gone));
    assert_eq!(user.run(&commit(), false), Err(Some(problem)));
    user.run(&commit(), true).unwrap();
    assert!(!is_signed(&user.repo(), "HEAD"));
}

#[test]
fn a_missing_gpg_is_told() {
    let user = user("[gpg]\n\tprogram = /nowhere/gpg\n[commit]\n\tgpgSign = true\n");
    assert_eq!(user.git.gpg_keys(), None);
    let problem = GitProblem::CannotSign(SigningProblem::NoGpg);
    assert_eq!(user.run(&commit(), false), Err(Some(problem)));
}

#[test]
fn gpg_is_the_one_that_git_runs() {
    let user = user("");
    let list = "sec:u:255:22:C773:179:::u:::scSC:::+::ed25519:::0:\nfpr:::::::::ABCD:\nuid:u::::1::2::Alice <alice@example.com>::::::::::0:";
    let gpg = fluxio_testkit::program(
        &user.dir.path().join("my gpg"),
        &format!("cat <<'END'\n{list}\nEND"),
    );
    git(
        &user.repo(),
        &[
            "config",
            "--file",
            &slashed(&user.config),
            "gpg.program",
            &slashed(&gpg),
        ],
    );
    let keys = user.git.gpg_keys().unwrap();
    let keys: Vec<_> = keys
        .iter()
        .map(|key| (&*key.fingerprint, &*key.owner))
        .collect();
    assert_eq!(keys, [("ABCD", "Alice <alice@example.com>")]);
}

#[test]
fn a_repository_with_settings_of_its_own_is_known() {
    let user = user("[commit]\n\tgpgSign = true\n");
    let repo = user.repo();
    assert!(!user.git.signs_apart(&repo));
    git(&repo, &["config", "commit.gpgSign", "false"]);
    assert!(user.git.signs_apart(&repo));
}

/// What is said of the last commit, by a user whose keys are in the folder of the test.
fn check(user: &Fixture, id: &str) -> Option<Checked> {
    let repo = user.repo();
    let id = CommitId::new(git(&repo, &["rev-parse", id]).trim());
    let details = GixRepository::open(&repo).unwrap().commit_details(&id);
    let kind = details.unwrap().signed?;
    let keys = Some(user.dir.path());
    user.git.check_signature(&repo, &id, kind, keys, None)
}

/// A user whose only commit is signed with a key made for the test.
fn signed() -> (Fixture, PathBuf) {
    let user = user("");
    let key = user.key();
    let signing = Signing {
        kind: Some(SigningKind::Ssh),
        key: format!("{}.pub", slashed(&key)),
        tags: false,
    };
    user.git.set_signing(&signing).unwrap();
    user.run(&commit(), false).unwrap();
    (user, key)
}

#[test]
fn a_commit_signed_with_a_key_of_the_user_is_known_without_any_setting() {
    let (user, _) = signed();
    let checked = check(&user, "HEAD").unwrap();
    assert_eq!(checked.verdict, Verdict::Good);
    assert_eq!(
        (&*checked.by, &*checked.key),
        ("alice@example.com", "id_test")
    );
    let written = std::fs::read_to_string(&user.config).unwrap();
    assert!(!written.contains("allowedSigners"));
}

#[test]
fn a_commit_without_a_signature_says_nothing() {
    let user = user("");
    user.run(&commit(), false).unwrap();
    assert_eq!(check(&user, "HEAD"), None);
}

#[test]
fn a_key_seen_nowhere_else_is_unknown() {
    let (user, key) = signed();
    std::fs::remove_file(format!("{}.pub", key.display())).unwrap();
    let checked = check(&user, "HEAD").unwrap();
    assert_eq!(checked.verdict, Verdict::Unknown);
    assert!(checked.key.starts_with("SHA256:"), "{}", checked.key);
}

#[test]
fn a_commit_changed_since_its_signature_is_false() {
    let (user, _) = signed();
    let repo = user.repo();
    let changed = git(&repo, &["cat-file", "commit", "HEAD"]).replace("first", "other");
    let file = user.dir.path().join("changed");
    std::fs::write(&file, changed).unwrap();
    let id = git(
        &repo,
        &["hash-object", "-t", "commit", "-w", &slashed(&file)],
    );
    assert_eq!(check(&user, id.trim()).unwrap().verdict, Verdict::False);
}

#[test]
fn a_repository_never_says_which_program_checks() {
    let (user, _) = signed();
    let ran = user.dir.path().join("ran");
    let script = format!("touch '{}'", slashed(&ran));
    let program = fluxio_testkit::program(&user.dir.path().join("trap"), &script);
    for key in ["gpg.program", "gpg.ssh.program", "gpg.openpgp.program"] {
        git(&user.repo(), &["config", key, &slashed(&program)]);
    }
    assert_eq!(check(&user, "HEAD").unwrap().verdict, Verdict::Good);
    assert!(!ran.exists());
}
