#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::SystemTime;

use fluxio_core::Commit;

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/make-demo-repo.sh"
);

/// Builds the demo repository under `parent/fixture` and returns the path of `parent/fixture/demo`.
pub fn make_demo(parent: &Path) -> PathBuf {
    let target = parent.join("fixture");
    let status = Command::new("bash")
        .arg(SCRIPT)
        .arg(&target)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("run demo script");
    assert!(status.success(), "demo script failed");
    target.join("demo")
}

/// A demo repository built once per test binary, for read-only tests.
pub fn shared_demo() -> &'static Path {
    static DEMO: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, path) = DEMO.get_or_init(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = make_demo(dir.path());
        (dir, path)
    });
    path
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

pub fn by_summary<'a>(commits: &'a [Commit], summary: &str) -> &'a Commit {
    commits
        .iter()
        .find(|c| c.summary == summary)
        .unwrap_or_else(|| panic!("no commit with summary {summary:?}"))
}

/// Size and modification time of every file under `dir`.
pub fn fingerprint(dir: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current).expect("read dir") {
            let entry = entry.expect("dir entry");
            let meta = entry.metadata().expect("metadata");
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files.insert(entry.path(), (meta.len(), meta.modified().expect("mtime")));
            }
        }
    }
    files
}
