use fluxio_testkit::{git, make_demo, slashed};

#[test]
fn each_demo_repository_is_whole_and_apart() {
    let dir = tempfile::tempdir().unwrap();
    let [one, two] = ["one", "two"].map(|name| make_demo(&dir.path().join(name)));
    assert_eq!(
        git(&one, &["log", "-1", "--format=%s"]),
        "Local work not pushed"
    );
    assert_eq!(git(&one, &["stash", "list"]).lines().count(), 2);
    assert_eq!(git(&one, &["status", "--porcelain"]), "");
    git(&one, &["push", "-q", "origin", "main"]);
    let pushed = git(&one, &["ls-remote", "origin", "main"]);
    assert_ne!(pushed, git(&two, &["ls-remote", "origin", "main"]));
    // Nothing leads back to the folder they were built in.
    let names = git(&two, &["config", "--get-regexp", "remote.*url"]);
    assert!(names.contains(&slashed(dir.path())), "{names}");
}
