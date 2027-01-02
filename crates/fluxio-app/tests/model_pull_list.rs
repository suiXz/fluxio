use std::collections::HashMap;

use fluxio_app::accounts::Account;
use fluxio_app::model::pull_list::{
    PullMark, has_text, hosted, main_remote, marks, mine_first, number_text, place_of,
};
use fluxio_core::{CommitId, GitRef, PullRequest, PullSource, RefKind, Remote, Service};

const HERE: &str = "4141414141414141414141414141414141414141";

fn remote(name: &str, address: &str) -> Remote {
    Remote {
        name: name.into(),
        addresses: vec![address.into()],
        push_addresses: Vec::new(),
        default_branch: None,
    }
}

fn pull(number: u64, author: &str, repo: Option<&str>, branch: &str, commit: &str) -> PullRequest {
    PullRequest {
        number,
        title: "Export as CSV".into(),
        author: author.into(),
        is_draft: false,
        source: PullSource {
            repo: repo.map(Into::into),
            branch: branch.into(),
            commit: commit.into(),
        },
        target: "main".into(),
        checks: None,
        page: String::new(),
    }
}

fn account(home: &str, service: Service) -> Account {
    Account {
        home: home.into(),
        service: service.code().into(),
        name: "alice".into(),
    }
}

#[test]
fn pull_requests_go_where_forks_come_from() {
    let fork = remote("origin", "git@github.com:alice/parser.git");
    let parent = remote("upstream", "https://github.com/team/parser.git");
    let other = remote("bruno", "https://github.com/bruno/parser.git");
    let all = [other.clone(), fork.clone(), parent];
    assert_eq!(main_remote(&all).unwrap().name, "upstream");
    assert_eq!(main_remote(&all[..2]).unwrap().name, "origin");
    assert_eq!(main_remote(&[other]).unwrap().name, "bruno");
    assert_eq!(main_remote(&[]), None);
    assert_eq!(hosted(&fork).unwrap().path, "alice/parser");
    // A folder is on no service.
    assert_eq!(hosted(&remote("origin", "/srv/parser.git")), None);
}

#[test]
fn an_account_says_what_a_server_is() {
    let known = hosted(&remote("origin", "https://github.com/team/parser.git")).unwrap();
    let own = hosted(&remote("origin", "https://git.example.org/team/parser.git")).unwrap();
    assert_eq!(place_of(&known, &[]), (Some(Service::GitHub), None));
    assert_eq!(place_of(&own, &[]), (None, None));
    let accounts = [
        account("https://github.com", Service::GitHub),
        account("https://git.example.org", Service::Gitea),
    ];
    let (service, found) = place_of(&own, &accounts);
    assert_eq!((service, found), (Some(Service::Gitea), Some(&accounts[1])));
    assert_eq!(place_of(&known, &accounts).1, Some(&accounts[0]));
}

#[test]
fn a_list_is_sorted_and_filtered() {
    let mut pulls = [
        pull(42, "bruno", None, "export", HERE),
        pull(41, "alice", None, "reports", HERE),
        pull(40, "chloe", None, "login", HERE),
    ];
    mine_first(&mut pulls, "alice");
    assert_eq!(pulls.each_ref().map(|pull| pull.number), [41, 42, 40]);
    let number = number_text(Service::GitLab, 42);
    assert_eq!(number, "!42");
    for filter in ["csv", " BRUNO ", "expo", "!42"] {
        assert!(has_text(&pulls[1], &number, filter), "{filter}");
    }
    assert!(!has_text(&pulls[1], &number, "login"));
}

#[test]
fn a_mark_follows_the_repository_too() {
    let branch = |remote: &str, name: &str| GitRef {
        name: format!("{remote}/{name}"),
        full_name: format!("refs/remotes/{remote}/{name}"),
        kind: RefKind::RemoteBranch {
            remote: remote.into(),
        },
        target: CommitId::new(HERE),
    };
    let remotes = [
        remote("origin", "git@github.com:team/parser.git"),
        remote("bruno", "git@github.com:bruno/parser.git"),
    ];
    let refs = [
        branch("origin", "export"),
        branch("bruno", "export"),
        branch("origin", "login"),
        branch("origin", "gone"),
    ];
    let newer = "4242424242424242424242424242424242424242";
    let pulls = [
        // The service may cut a commit short.
        pull(42, "bruno", Some("Bruno/parser"), "export", &HERE[..12]),
        pull(41, "alice", Some("team/parser"), "login", newer),
        pull(40, "chloe", None, "gone", HERE),
    ];
    let marks = marks(&pulls, &remotes, &refs, &HashMap::new());
    let mark = |index, is_behind| PullMark { index, is_behind };
    let expected = [
        ("refs/remotes/bruno/export".to_owned(), mark(0, false)),
        ("refs/remotes/origin/login".to_owned(), mark(1, true)),
    ];
    assert_eq!(marks, HashMap::from(expected));
}
