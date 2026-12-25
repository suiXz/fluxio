use fluxio_core::{FlowKind, GitFlow};

#[test]
fn a_branch_is_known_by_its_prefix() {
    let flow = GitFlow::default();
    assert_eq!(
        flow.part_of("feature/export/csv"),
        Some((FlowKind::Feature, "export/csv"))
    );
    assert_eq!(
        flow.part_of("hotfix/1.0.1"),
        Some((FlowKind::Hotfix, "1.0.1"))
    );
    for other in ["main", "develop", "topic/a", "feature/", "features"] {
        assert_eq!(flow.part_of(other), None, "{other}");
    }
}

#[test]
fn an_empty_prefix_takes_no_branch_and_the_longest_one_wins() {
    let flow = GitFlow {
        feature: String::new(),
        release: "r/".into(),
        hotfix: "r/fix/".into(),
        ..GitFlow::default()
    };
    assert_eq!(flow.part_of("anything"), None);
    assert_eq!(flow.part_of("r/1.2"), Some((FlowKind::Release, "1.2")));
    assert_eq!(flow.part_of("r/fix/1"), Some((FlowKind::Hotfix, "1")));
}

#[test]
fn develop_stays_itself_even_under_a_prefix() {
    let flow = GitFlow {
        develop: "feature/next".into(),
        ..GitFlow::default()
    };
    assert_eq!(flow.part_of("feature/next"), None);
}
