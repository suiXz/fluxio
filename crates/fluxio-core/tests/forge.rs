use fluxio_core::{CheckState, HostedRepo, PullSource, Service};

fn read(address: &str) -> Option<(String, String)> {
    HostedRepo::of_address(address).map(|repo| (repo.server, repo.path))
}

#[test]
fn the_address_of_a_remote_says_where_the_repository_is() {
    for (address, server, path) in [
        ("https://github.com/a/b.git", "https://github.com", "a/b"),
        ("https://me:t@GitHub.com/a/b/", "https://github.com", "a/b"),
        ("git@github.com:a/b.git", "https://github.com", "a/b"),
        (
            "ssh://git@ssh.github.com:443/a/b",
            "https://github.com",
            "a/b",
        ),
        (
            "git@altssh.gitlab.com:a/b/c.git",
            "https://gitlab.com",
            "a/b/c",
        ),
        (
            "ssh://git@git.example.test:2222/a/b.git",
            "https://git.example.test",
            "a/b",
        ),
        (
            "http://git.example.test:3000/a/b",
            "http://git.example.test:3000",
            "a/b",
        ),
    ] {
        let expected = Some((server.to_owned(), path.to_owned()));
        assert_eq!(read(address), expected, "{address}");
    }
}

#[test]
fn every_address_of_azure_devops_leads_to_the_same_place() {
    for address in [
        "https://dev.azure.com/org/proj/_git/repo",
        "https://org@dev.azure.com/org/proj/_git/repo",
        "git@ssh.dev.azure.com:v3/org/proj/repo",
        "https://org.visualstudio.com/proj/_git/repo",
        "https://org.visualstudio.com/DefaultCollection/proj/_git/repo",
        "org@vs-ssh.visualstudio.com:v3/org/proj/repo",
    ] {
        let expected = ("https://dev.azure.com".into(), "org/proj/repo".into());
        assert_eq!(read(address), Some(expected), "{address}");
    }
    let short = read("https://dev.azure.com/org/_git/repo").expect("a repository");
    assert_eq!(short.1, "org/repo/repo");
}

#[test]
fn what_is_not_on_the_web_is_left_alone() {
    for address in [
        "",
        "/srv/git/a/b.git",
        "../b",
        "C:\\code\\b",
        "file:///srv/a/b",
        "https://github.com",
        "https://github.com/a",
        "https://github.com/a/../b",
        "https://github.com/a/b?c",
        "https://github.com/a//b",
        "https://dev.azure.com/org",
    ] {
        assert_eq!(read(address), None, "{address}");
    }
}

#[test]
fn only_a_known_server_says_its_service() {
    for (address, service) in [
        ("https://github.com/a/b", Some(Service::GitHub)),
        ("https://gitlab.com/a/b", Some(Service::GitLab)),
        ("https://bitbucket.org/a/b", Some(Service::Bitbucket)),
        ("https://codeberg.org/a/b", Some(Service::Gitea)),
        (
            "https://dev.azure.com/a/b/_git/c",
            Some(Service::AzureDevOps),
        ),
        ("https://github.com.example.test/a/b", None),
        ("http://github.com:81/a/b", None),
    ] {
        let repo = HostedRepo::of_address(address).expect("a repository");
        assert_eq!(repo.service(), service, "{address}");
    }
}

#[test]
fn a_pull_request_belongs_to_one_branch_of_one_repository() {
    let source = PullSource {
        repo: Some("Team/Parser".into()),
        branch: "main".into(),
        commit: "5739c9236af3".into(),
    };
    assert!(source.is("team/parser", "main"));
    assert!(!source.is("fork/parser", "main"));
    assert!(!source.is("team/parser", "Main"));
    assert!(source.is_at("5739c9236af33299e21583a13d2fb510f6b764e4"));
    assert!(!source.is_at("5739c9236bf33299e21583a13d2fb510f6b764e4"));

    let deleted = PullSource {
        repo: None,
        commit: String::new(),
        ..source
    };
    assert!(!deleted.is("team/parser", "main"));
    assert!(!deleted.is_at("5739c9236af33299e21583a13d2fb510f6b764e4"));
}

#[test]
fn all_the_checks_make_one_state() {
    use CheckState::{Failed, Hidden, Nothing, Passed, Running};
    for (states, all) in [
        (vec![], Nothing),
        (vec![Passed, Nothing], Passed),
        (vec![Passed, Running], Running),
        (vec![Running, Failed, Passed], Failed),
        (vec![Hidden, Nothing], Hidden),
    ] {
        assert_eq!(CheckState::of_all(states.clone()), all, "{states:?}");
    }
}
