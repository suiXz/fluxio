use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_git::create::{CloneRequest, Creator};
use fluxio_git::identity::{Identity, UserConfig};
use fluxio_git::profile::ProfileConfig;
use fluxio_git::programs::TerminalEnv;
use fluxio_git::signing::{Signing, SigningKind};
use fluxio_testkit::{git, slashed};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    repo: PathBuf,
    git: UserConfig,
}

/// A repository, and a git whose user settings are only `config`.
fn fixture(config: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let repo = base.join("work/repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    let file = base.join("config");
    std::fs::write(&file, config).unwrap();
    let script = format!(
        "unset GIT_CONFIG_COUNT\nGIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL='{}' exec git \"$@\"",
        slashed(&file)
    );
    let program = fluxio_testkit::program(&base.join("git-for-tests"), &script);
    let env = TerminalEnv::default();
    Fixture {
        _dir: dir,
        base,
        repo,
        git: UserConfig { program, env },
    }
}

const HOME: &str = "[user]\n\tname = Alice\n\temail = alice@example.org\n";

fn identity(name: &str, email: &str) -> Identity {
    Identity {
        name: name.into(),
        email: email.into(),
    }
}

fn work() -> ProfileConfig {
    ProfileConfig {
        identity: identity("Alice Martin", "alice.martin@example.com"),
        ssh_key: Some("/keys of Alice/it's work".into()),
        signing: Signing {
            kind: Some(SigningKind::Ssh),
            key: "~/.ssh/work.pub".into(),
            tags: true,
        },
    }
}

impl Fixture {
    fn file(&self) -> PathBuf {
        self.repo.join(".git/config")
    }

    fn own(&self, key: &str) -> Option<String> {
        self.value(&self.repo, key)
    }

    fn value(&self, repo: &Path, key: &str) -> Option<String> {
        let mut command = std::process::Command::new("git");
        command
            .current_dir(repo)
            .args(["config", "--local", "--get", key]);
        let said = command.output().unwrap();
        let said_so = said.status.success();
        said_so.then(|| String::from_utf8(said.stdout).unwrap().trim().to_owned())
    }
}

#[test]
fn a_profile_is_written_in_its_repository_alone_and_taken_back() {
    let f = fixture(HOME);
    let before = std::fs::read_to_string(f.file()).unwrap();
    let user = std::fs::read_to_string(f.base.join("config")).unwrap();
    let known = f.git.repo_identity(&f.repo);
    assert_eq!(known.identity, identity("Alice", "alice@example.org"));
    assert!(!known.is_own && f.git.is_free_for_profile(&f.repo));

    f.git.set_profile(&f.repo, &work()).unwrap();
    let used = f.git.repo_identity(&f.repo);
    assert_eq!(used.identity, work().identity);
    assert!(used.is_own && !f.git.is_free_for_profile(&f.repo));
    assert_eq!(
        f.own("core.sshCommand").unwrap(),
        r"ssh -i '/keys of Alice/it'\''s work' -o IdentitiesOnly=yes"
    );
    for (key, value) in [
        ("gpg.format", "ssh"),
        ("user.signingKey", "~/.ssh/work.pub"),
        ("commit.gpgSign", "true"),
        ("tag.forceSignAnnotated", "true"),
    ] {
        assert_eq!(f.own(key).as_deref(), Some(value), "{key}");
    }

    f.git.clear_profile(&f.repo).unwrap();
    assert_eq!(f.git.repo_identity(&f.repo), known);
    let kept = |text: &str| -> Vec<String> {
        let settings = text.lines().filter(|line| line.contains('='));
        settings.map(|line| line.trim().to_owned()).collect()
    };
    assert_eq!(
        kept(&std::fs::read_to_string(f.file()).unwrap()),
        kept(&before)
    );
    assert_eq!(
        std::fs::read_to_string(f.base.join("config")).unwrap(),
        user
    );
}

#[test]
fn another_profile_leaves_nothing_of_the_one_before() {
    let f = fixture(&format!("{HOME}[commit]\n\tgpgSign = true\n"));
    f.git.set_profile(&f.repo, &work()).unwrap();
    let other = ProfileConfig {
        identity: identity("Bob", "bob@example.net"),
        ..Default::default()
    };
    f.git.set_profile(&f.repo, &other).unwrap();
    assert_eq!(f.git.repo_identity(&f.repo).identity, other.identity);
    for key in ["core.sshCommand", "gpg.format", "user.signingKey"] {
        assert_eq!(f.own(key), None, "{key}");
    }
    // The key of the user is not the one of Bob.
    assert_eq!(f.own("commit.gpgSign").as_deref(), Some("false"));
    let written = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    f.git.set_profile(&f.repo, &other).unwrap();
    let again = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    assert_eq!(written, again, "nothing changes, nothing is written");
}

#[test]
fn an_ssh_command_of_the_user_stays() {
    let f = fixture(&format!("{HOME}[core]\n\tsshCommand = ssh -F other\n"));
    f.git.set_profile(&f.repo, &work()).unwrap();
    let command = f.own("core.sshCommand").unwrap();
    assert!(command.starts_with("ssh -F other -i '"), "{command}");

    f.git.clear_profile(&f.repo).unwrap();
    git(&f.repo, &["config", "core.sshCommand", "ssh -v"]);
    assert!(!f.git.is_free_for_profile(&f.repo));
    f.git.clear_profile(&f.repo).unwrap();
    assert_eq!(f.own("core.sshCommand").as_deref(), Some("ssh -v"));
}

#[test]
fn an_identity_chosen_by_folder_is_the_one_of_the_repository() {
    let f = fixture("");
    let work = f.base.join("work.config");
    std::fs::write(&work, "[user]\n\temail = alice.martin@example.com\n").unwrap();
    let place = slashed(&f.base.join("work"));
    let config = format!(
        "{HOME}[includeIf \"gitdir:{place}/\"]\n\tpath = \"{}\"\n",
        slashed(&work)
    );
    std::fs::write(f.base.join("config"), config).unwrap();
    let known = f.git.repo_identity(&f.repo);
    assert_eq!(
        known.identity,
        identity("Alice", "alice.martin@example.com")
    );
    assert!(known.is_own && !f.git.is_free_for_profile(&f.repo));
}

#[test]
fn a_linked_worktree_is_left_to_its_repository() {
    let f = fixture(HOME);
    git(&f.repo, &["commit", "-q", "--allow-empty", "-m", "One"]);
    let tree = f.base.join("tree");
    let to = tree.display().to_string();
    git(&f.repo, &["worktree", "add", "-q", &to]);
    assert!(!f.git.is_free_for_profile(&tree));
    assert!(f.git.is_free_for_profile(&f.repo));
}

#[test]
fn a_clone_is_made_with_the_profile_and_keeps_it() {
    let f = fixture(HOME);
    git(&f.repo, &["commit", "-q", "--allow-empty", "-m", "One"]);
    let request = CloneRequest {
        address: f.repo.display().to_string(),
        folder: f.base.join("copy"),
        submodules: false,
        scope: Default::default(),
        without_folders: false,
        profile: Some(work()),
    };
    let creator = Creator {
        program: f.git.program.clone(),
        env: f.git.env.clone(),
    };
    let never = AtomicBool::new(false);
    creator.clone_repository(&request, &never, |_| {}).unwrap();
    let used = f.git.repo_identity(&request.folder);
    assert_eq!(used.identity, work().identity);
    let command = f.value(&request.folder, "core.sshCommand").unwrap();
    assert!(command.contains("it'\\''s work"), "{command}");
}

#[test]
fn a_clone_reaches_the_server_with_the_key_of_the_profile() {
    let f = fixture(HOME);
    let (log, ssh) = (f.base.join("log"), f.base.join("my-ssh"));
    let script = format!("printf '%s\\n' \"$@\" > '{}'\nexit 1", slashed(&log));
    let ssh = slashed(&fluxio_testkit::program(&ssh, &script));
    let config = format!("{HOME}[core]\n\tsshCommand = '{ssh}'\n[ssh]\n\tvariant = simple\n");
    std::fs::write(f.base.join("config"), config).unwrap();
    let request = CloneRequest {
        address: "git@example.com:team/site.git".into(),
        folder: f.base.join("copy"),
        submodules: true,
        scope: Default::default(),
        without_folders: false,
        profile: Some(work()),
    };
    let creator = Creator {
        program: f.git.program.clone(),
        env: f.git.env.clone(),
    };
    let never = AtomicBool::new(false);
    let result = creator.clone_repository(&request, &never, |_| {});
    assert!(result.is_err());
    let said = std::fs::read_to_string(log).unwrap();
    let said: Vec<&str> = said.lines().take(4).collect();
    assert_eq!(
        said,
        ["-i", "/keys of Alice/it's work", "-o", "IdentitiesOnly=yes"]
    );
}
