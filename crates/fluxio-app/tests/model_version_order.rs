use fluxio_app::model::version_order::{newest_first, next_minor, parse};

fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    names.sort_by(|a, b| newest_first(a, b));
    names
}

#[test]
fn reads_versions_with_or_without_a_prefix() {
    let version = parse("v1.4.2").unwrap();
    assert_eq!(
        (version.prefix, version.numbers, version.pre),
        ("v", vec![1, 4, 2], None)
    );
    assert_eq!(parse("1.4").unwrap().numbers, [1, 4]);
    assert_eq!(parse("v1.2.0-rc.1").unwrap().pre, Some("rc.1"));
    for name in ["demo", "v1", "release-1.0", "v1.x", "v1.2-", "1.2.3.a"] {
        assert_eq!(parse(name), None, "{name}");
    }
}

#[test]
fn sorts_versions_newest_first_then_other_names() {
    let names = [
        "demo",
        "v0.9.0",
        "v0.10.0",
        "v0.9.0-rc.1",
        "v0.9.0-rc.10",
        "v0.9.0-rc.2",
        "alpha",
        "v1.0",
    ];
    assert_eq!(
        sorted(&names),
        [
            "v1.0",
            "v0.10.0",
            "v0.9.0",
            "v0.9.0-rc.10",
            "v0.9.0-rc.2",
            "v0.9.0-rc.1",
            "alpha",
            "demo"
        ]
    );
}

#[test]
fn proposes_the_next_minor_version() {
    assert_eq!(next_minor("v1.4.2").as_deref(), Some("v1.5.0"));
    assert_eq!(next_minor("1.4").as_deref(), Some("1.5"));
    assert_eq!(next_minor("v0.15.0").as_deref(), Some("v0.16.0"));
    assert_eq!(next_minor("demo"), None);
}
