//! The checks made before a release, on a copy of the files that carry the version.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const PLIST: &str = "<key>CFBundleShortVersionString</key>\n    <string>1.2.3</string>\n";
const CHANGELOG: &str = "# Changelog\n\n## [1.2.3] - 2026-01-02\n\n### Added\n\n- New.\n\n\
    ## [1.2.2] - 2026-01-01\n\n- Old.\n\n[1.2.3]: https://example.test\n";

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["scripts", "packaging", "crates/one", "crates/two"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::copy(
        Path::new(ROOT).join("scripts/check-release.sh"),
        root.join("scripts/check-release.sh"),
    )
    .unwrap();
    fs::write(root.join("packaging/Info.plist"), PLIST).unwrap();
    fs::write(root.join("CHANGELOG.md"), CHANGELOG).unwrap();
    fs::write(root.join("README.md"), readme("1.2")).unwrap();
    for name in ["one", "two"] {
        fs::write(manifest(root, name), "[package]\nversion = \"1.2.3\"\n").unwrap();
    }
    for language in ["", "fr"] {
        fs::create_dir_all(news(root, language).parent().unwrap()).unwrap();
        fs::write(news(root, language), "## 1.2\n\nNew.\n").unwrap();
    }
    dir
}

fn readme(version: &str) -> String {
    let site = "https://suixz.github.io/fluxio";
    format!("<a href=\"{site}/{version}/\">Guide</a>\n<a href=\"{site}/{version}/fr/\">Guide</a>\n")
}

/// What the site says of the versions.
fn news(root: &Path, language: &str) -> std::path::PathBuf {
    root.join("site/src/content/docs")
        .join(language)
        .join("whats-new.mdx")
}

fn manifest(root: &Path, name: &str) -> std::path::PathBuf {
    root.join("crates").join(name).join("Cargo.toml")
}

fn check(root: &Path) -> Output {
    // Read by bash, not executed: a script just copied may still be busy in the fork of another test.
    Command::new(fluxio_testkit::bash())
        .arg(fluxio_testkit::slashed(
            &root.join("scripts/check-release.sh"),
        ))
        .arg(fluxio_testkit::slashed(&root.join("notes.md")))
        .output()
        .unwrap()
}

fn refusal(root: &Path) -> String {
    let output = check(root);
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn gives_the_version_and_its_changelog_entry() {
    let dir = repository();
    let output = check(dir.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1.2.3\n");
    let notes = fs::read_to_string(dir.path().join("notes.md")).unwrap();
    assert_eq!(notes.trim(), "### Added\n\n- New.");
}

#[test]
fn refuses_a_crate_left_on_another_version() {
    let dir = repository();
    fs::write(manifest(dir.path(), "two"), "version = \"1.2.2\"\n").unwrap();
    assert!(refusal(dir.path()).contains("crates/two/Cargo.toml"));
}

#[test]
fn refuses_a_version_without_a_changelog_entry() {
    let dir = repository();
    fs::write(dir.path().join("CHANGELOG.md"), "# Changelog\n").unwrap();
    assert!(refusal(dir.path()).contains("CHANGELOG.md"));
}

#[test]
fn refuses_a_version_that_the_site_does_not_tell_in_both_languages() {
    for language in ["", "fr"] {
        let dir = repository();
        fs::write(news(dir.path(), language), "## 1.1\n").unwrap();
        assert!(refusal(dir.path()).contains("nothing about version 1.2"));
    }
}

#[test]
fn keeps_only_the_news_of_the_major_version_on_the_site() {
    let dir = repository();
    let tell = |news_of: &str| fs::write(news(dir.path(), "fr"), news_of).unwrap();
    tell("## 1.2\n\nNew.\n\n## 1.0\n\nOld.\n");
    assert!(check(dir.path()).status.success());
    tell("## 1.2\n\nNew.\n\n## 0.27\n\nOlder.\n");
    assert!(refusal(dir.path()).contains("only the news of 1.x stay"));
}

#[test]
fn refuses_to_lose_the_guide_of_an_older_version() {
    let dir = repository();
    fs::write(news(dir.path(), ""), "## 1.2\n\nNew.\n\n## 1.1\n\nOld.\n").unwrap();
    let versions = dir.path().join("site/versions.json");
    fs::write(&versions, "{\n  \"1.0\": \"abc\"\n}\n").unwrap();
    assert!(refusal(dir.path()).contains("no commit for the guide of 1.1"));
    fs::write(&versions, "{\n  \"1.1\": \"def\"\n}\n").unwrap();
    assert!(check(dir.path()).status.success());
}

#[test]
fn refuses_a_readme_that_opens_the_guide_of_another_version() {
    let dir = repository();
    let write = |text: String| fs::write(dir.path().join("README.md"), text).unwrap();
    write(readme("1.1"));
    assert!(refusal(dir.path()).contains("the guide of 1.2"));
    write(readme("1.2").replacen("/1.2", "", 1));
    assert!(refusal(dir.path()).contains("the guide of 1.2"));
}
