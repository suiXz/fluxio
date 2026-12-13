mod common;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::{git, make_demo};
use fluxio_core::{CommitId, RepositoryReader, TagInfo};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem, PushReport};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    origin: PathBuf,
    user: Git,
}

/// The demo repository, with its `main` and tags on `origin`.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["push", "-q", "--set-upstream", "origin", "main"]);
    // An annotated tag needs a tagger, and a test machine may have no name for that.
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: demo.clone(),
    };
    Fixture {
        origin: demo.parent().unwrap().join("origin.git"),
        _dir: dir,
        demo,
        user,
    }
}

impl Fixture {
    fn head(&self) -> CommitId {
        CommitId::new(git(&self.demo, &["rev-parse", "HEAD"]))
    }

    fn tag(&self, name: &str) -> Option<TagInfo> {
        let repo = GixRepository::open(&self.demo).unwrap();
        repo.tags()
            .unwrap()
            .into_iter()
            .find(|tag| tag.name == name)
    }

    fn remote_tags(&self) -> String {
        git(&self.origin, &["tag", "--list"])
    }

    fn push(&self, action: &GitAction) -> Result<PushReport, GitProblem> {
        let cancelled = AtomicBool::new(false);
        self.user
            .push_report(action, &cancelled)
            .map_err(|failure| failure.problem.expect(&failure.message))
    }

    fn create(&self, name: &str, message: Option<&str>) {
        let action = GitAction::CreateTag {
            name: name.into(),
            at: self.head(),
            message: message.map(Into::into),
        };
        self.user.run(&action).unwrap();
    }
}

fn problem(result: Result<(), fluxio_git::actions::GitFailure>) -> GitProblem {
    result.unwrap_err().problem.unwrap()
}

#[test]
fn reads_annotated_and_lightweight_tags() {
    let f = fixture();
    let light = f.tag("v0.1").unwrap();
    assert_eq!(light.annotation, None);
    assert_eq!(light.commit.as_ref(), Some(&light.object));

    let annotated = f.tag("v1.0").unwrap();
    let annotation = annotated.annotation.unwrap();
    assert_eq!(annotation.message, "Release 1.0");
    assert!(!annotation.signed);
    assert!(annotation.tagger.is_some());
    assert_ne!(annotated.commit.as_ref(), Some(&annotated.object));
}

#[test]
fn creates_an_annotated_tag_without_any_editor() {
    let f = fixture();
    f.create("v2.0", Some("Second release\n\nWith a body"));
    let tag = f.tag("v2.0").unwrap();
    assert_eq!(tag.commit, Some(f.head()));
    let annotation = tag.annotation.unwrap();
    assert_eq!(annotation.message, "Second release\n\nWith a body");
    assert_eq!(annotation.tagger.unwrap().name, "Test");
}

#[test]
fn creates_a_lightweight_tag() {
    let f = fixture();
    f.create("mark", None);
    let tag = f.tag("mark").unwrap();
    assert_eq!(tag.object, f.head());
    assert_eq!(tag.annotation, None);
}

#[test]
fn refuses_a_taken_or_invalid_name() {
    let f = fixture();
    let create = |name: &str| GitAction::CreateTag {
        name: name.into(),
        at: f.head(),
        message: None,
    };
    assert_eq!(problem(f.user.run(&create("v1.0"))), GitProblem::TagExists);
    for name in ["-d", "a..b", "with space"] {
        let refused = problem(f.user.run(&create(name)));
        assert_eq!(refused, GitProblem::InvalidName(name.into()));
    }
}

#[test]
fn deletes_a_tag_then_restores_the_same_object() {
    let f = fixture();
    let before = f.tag("v1.0").unwrap();
    let object = before.object.clone();
    let delete = GitAction::DeleteTag {
        name: "v1.0".into(),
        object: object.clone(),
    };
    f.user.run(&delete).unwrap();
    assert_eq!(f.tag("v1.0"), None);

    let restore = GitAction::RestoreTag {
        name: "v1.0".into(),
        object,
    };
    f.user.run(&restore).unwrap();
    assert_eq!(f.tag("v1.0"), Some(before));
    assert_eq!(problem(f.user.run(&restore)), GitProblem::TagExists);
}

#[test]
fn does_not_delete_a_tag_that_has_moved() {
    let f = fixture();
    let old = f.tag("v0.1").unwrap().object;
    git(&f.demo, &["tag", "--force", "v0.1", "HEAD"]);
    let delete = GitAction::DeleteTag {
        name: "v0.1".into(),
        object: old,
    };
    assert_eq!(problem(f.user.run(&delete)), GitProblem::TagMoved);
    assert!(f.tag("v0.1").is_some());
}

#[test]
fn pushes_one_tag_and_says_when_it_is_already_there() {
    let f = fixture();
    let push = GitAction::PushTag {
        name: "v1.0".into(),
        remote: "origin".into(),
    };
    let report = f.push(&push).unwrap();
    assert_eq!(report.sent, ["v1.0"]);
    assert!(f.remote_tags().contains("v1.0"));
    assert_eq!(f.push(&push).unwrap().already, ["v1.0"]);
    // run() gives the same push, without the report.
    f.user.run(&push).unwrap();
}

#[test]
fn refuses_to_replace_a_tag_of_the_remote() {
    let f = fixture();
    let push = GitAction::PushTag {
        name: "v0.1".into(),
        remote: "origin".into(),
    };
    f.push(&push).unwrap();
    git(&f.demo, &["tag", "--force", "v0.1", "HEAD"]);
    assert_eq!(f.push(&push), Err(GitProblem::TagExistsOnRemote));
}

#[test]
fn pushes_every_tag() {
    let f = fixture();
    f.push(&GitAction::PushTag {
        name: "v0.1".into(),
        remote: "origin".into(),
    })
    .unwrap();
    let all = GitAction::PushTags {
        remote: "origin".into(),
    };
    let report = f.push(&all).unwrap();
    assert_eq!(report.sent, ["v1.0"]);
    let report = f.push(&all).unwrap();
    assert!(report.sent.is_empty());
}

#[test]
fn deletes_a_tag_on_the_remote_even_when_it_is_not_there() {
    let f = fixture();
    let push = GitAction::PushTag {
        name: "v1.0".into(),
        remote: "origin".into(),
    };
    f.push(&push).unwrap();
    let delete = GitAction::DeleteRemoteTag {
        name: "v1.0".into(),
        remote: "origin".into(),
    };
    assert_eq!(f.push(&delete).unwrap().deleted, ["v1.0"]);
    assert!(!f.remote_tags().contains("v1.0"));
    assert_eq!(f.push(&delete).unwrap().absent, ["v1.0"]);
    // The local tag stays.
    assert!(f.tag("v1.0").is_some());
}

#[test]
fn a_branch_of_the_same_name_is_left_alone() {
    let f = fixture();
    git(&f.demo, &["branch", "v1.0"]);
    git(&f.demo, &["push", "-q", "origin", "refs/heads/v1.0"]);
    let object = f.tag("v1.0").unwrap().object;
    f.push(&GitAction::PushTag {
        name: "v1.0".into(),
        remote: "origin".into(),
    })
    .unwrap();
    f.push(&GitAction::DeleteRemoteTag {
        name: "v1.0".into(),
        remote: "origin".into(),
    })
    .unwrap();
    f.user
        .run(&GitAction::DeleteTag {
            name: "v1.0".into(),
            object,
        })
        .unwrap();
    let branches = git(&f.demo, &["branch", "--list", "v1.0"]);
    assert!(branches.contains("v1.0"));
    let remote = git(&f.origin, &["branch", "--list", "v1.0"]);
    assert!(remote.contains("v1.0"));
}

#[test]
fn tag_pushes_use_the_network() {
    let push = GitAction::PushTags {
        remote: "origin".into(),
    };
    assert!(push.uses_network());
    let create = GitAction::CreateTag {
        name: "v".into(),
        at: CommitId::new("0".repeat(40)),
        message: None,
    };
    assert!(!create.uses_network());
}

#[test]
fn says_a_tag_is_signed_without_checking_it() {
    let f = fixture();
    let content = format!(
        "object {}\ntype commit\ntag signed\ntagger Test <test@example.test> 1700000000 +0100\n\n\
         Signed release\n-----BEGIN PGP SIGNATURE-----\n\nabc\n-----END PGP SIGNATURE-----\n",
        f.head()
    );
    let path = f.demo.join("tag.txt");
    std::fs::write(&path, content).unwrap();
    let file = path.to_str().unwrap();
    let object = git(&f.demo, &["hash-object", "-t", "tag", "-w", file]);
    git(&f.demo, &["update-ref", "refs/tags/signed", &object]);
    let annotation = f.tag("signed").unwrap().annotation.unwrap();
    assert!(annotation.signed);
    assert_eq!(annotation.message, "Signed release");
}

#[test]
fn lists_a_tag_on_a_tree_without_a_commit() {
    let f = fixture();
    git(&f.demo, &["tag", "tree", "HEAD^{tree}"]);
    let tag = f.tag("tree").unwrap();
    assert_eq!(tag.commit, None);
    assert_eq!(tag.annotation, None);
}

#[test]
fn checks_out_a_tag_on_no_branch() {
    let f = fixture();
    let commit = f.tag("v1.0").unwrap().commit.unwrap();
    let detach = GitAction::Detach {
        tag: "v1.0".into(),
        at: commit.clone(),
    };
    f.user.run(&detach).unwrap();
    assert_eq!(git(&f.demo, &["branch", "--show-current"]), "");
    assert_eq!(f.head(), commit);
}
