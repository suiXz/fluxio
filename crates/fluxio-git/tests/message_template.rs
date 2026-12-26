//! The template of commit messages: found where git looks for it, written on demand.

mod common;

use std::path::PathBuf;

use common::{git, make_demo};
use fluxio_core::{MessageTemplate, RepositoryReader, TemplateScope};
use fluxio_git::GixRepository;
use fluxio_git::message_template::TemplateSetting;
use fluxio_testkit::{program, slashed};

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = fluxio_testkit::real_path(&make_demo(dir.path()));
        Self { dir, root }
    }

    fn read(&self) -> MessageTemplate {
        GixRepository::open(&self.root).unwrap().message_template()
    }

    fn setting(&self) -> TemplateSetting {
        TemplateSetting {
            git: "git".into(),
            env: Default::default(),
            root: self.root.clone(),
        }
    }

    fn write(&self, text: &str) {
        std::fs::write(self.root.join(".gitmessage"), text).unwrap();
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.root.join(".gitmessage")).unwrap()
    }
}

#[test]
fn a_template_is_written_then_used_then_removed() {
    let fixture = Fixture::new();
    let setting = fixture.setting();
    assert_eq!(fixture.read(), MessageTemplate::default());
    setting
        .save("type: subject\n", TemplateScope::Here, &fixture.read())
        .unwrap();
    let template = fixture.read();
    let used = template.used.clone().unwrap();
    assert_eq!(used.text.as_deref(), Some("type: subject\n"));
    assert_eq!(used.scope, TemplateScope::Here);
    assert_eq!(used.file, fixture.root.join(".gitmessage"));
    assert_eq!(template.offered, None);
    setting
        .save("other", TemplateScope::Here, &template)
        .unwrap();
    assert_eq!(fixture.file(), "other\n");
    setting.remove(TemplateScope::Here).unwrap();
    let template = fixture.read();
    assert_eq!(template.used, None);
    assert_eq!(template.offered.as_deref(), Some("other\n"));
}

#[test]
fn a_template_set_elsewhere_is_changed_where_it_is() {
    let fixture = Fixture::new();
    let file = fixture.root.join("docs.txt");
    std::fs::write(&file, "from windows\r\n# why\r\n").unwrap();
    git(&fixture.root, &["config", "commit.template", "docs.txt"]);
    git(&fixture.root, &["config", "core.commentChar", ";"]);
    let template = fixture.read();
    assert_eq!(template.comment, ";");
    let used = template.used.clone().unwrap();
    assert_eq!(used.text.as_deref(), Some("from windows\n# why\n"));
    fixture
        .setting()
        .save("new", TemplateScope::Here, &template)
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");
    assert!(!fixture.root.join(".gitmessage").exists());
}

#[test]
fn a_file_never_shown_is_not_replaced() {
    let fixture = Fixture::new();
    let before = fixture.read();
    fixture.write("mine\n");
    let failure = fixture.setting().save("x", TemplateScope::Here, &before);
    assert_eq!(
        failure.unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fixture.file(), "mine\n");
    // Used as it is, it stays the same to the last byte.
    fixture.write("mine: \r\n");
    let setting = fixture.setting();
    setting
        .save("mine:", TemplateScope::Here, &fixture.read())
        .unwrap();
    assert_eq!(fixture.file(), "mine: \r\n");
    setting.remove(TemplateScope::Here).unwrap();
    // Seen, it can be.
    fixture
        .setting()
        .save("x", TemplateScope::Here, &fixture.read())
        .unwrap();
    assert_eq!(fixture.file(), "x\n");
}

#[test]
fn a_missing_file_is_not_a_trouble() {
    let fixture = Fixture::new();
    git(&fixture.root, &["config", "commit.template", "gone.txt"]);
    assert_eq!(fixture.read().used.unwrap().text, None);
}

#[test]
fn a_template_for_all_the_repositories_takes_the_place_of_the_one_here() {
    let fixture = Fixture::new();
    let home = fixture.dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let script = format!(
        "export HOME='{0}' GIT_CONFIG_GLOBAL='{0}/.gitconfig'\nexec git \"$@\"",
        slashed(&home)
    );
    let program = program(&fixture.dir.path().join("their-git"), &script);
    let setting = TemplateSetting {
        git: program,
        ..fixture.setting()
    };
    setting
        .save("here", TemplateScope::Here, &fixture.read())
        .unwrap();
    setting
        .save("everywhere", TemplateScope::Everywhere, &fixture.read())
        .unwrap();
    let text = std::fs::read_to_string(home.join(".gitmessage")).unwrap();
    assert_eq!(text, "everywhere\n");
    let config = std::fs::read_to_string(home.join(".gitconfig")).unwrap();
    assert!(config.contains("template = ~/.gitmessage"), "{config}");
    // No setting of the repository is left in its way; its file is.
    assert_eq!(fixture.read().used, None);
    assert_eq!(fixture.file(), "here\n");
}
