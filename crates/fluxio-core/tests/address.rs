use fluxio_core::{Remote, folder_of_address, is_token, safe_to_copy, without_secrets};

#[test]
fn the_folder_is_the_name_of_the_repository() {
    for (address, folder) in [
        ("git@example.test:team/parser.git", "parser"),
        ("https://example.test/team/parser", "parser"),
        (" https://example.test/team/parser.git/ ", "parser"),
        ("host:parser.git", "parser"),
        ("/srv/git/parser/.git", "parser"),
        ("C:\\code\\parser", "parser"),
        ("", ""),
    ] {
        assert_eq!(folder_of_address(address), folder, "{address}");
    }
}

#[test]
fn passwords_and_tokens_are_hidden() {
    for (text, shown) in [
        (
            "https://me:secret@example.test/a.git",
            "https://•••@example.test/a.git",
        ),
        (
            "https://token@example.test/a.git",
            "https://•••@example.test/a.git",
        ),
        (
            "ssh://git:secret@example.test/a.git",
            "ssh://git:•••@example.test/a.git",
        ),
        (
            "https://me:p@ss@example.test/a.git",
            "https://•••@example.test/a.git",
        ),
        (
            "fatal: unable to access 'https://t@a.test/x/': no\nhttp://u:p@b.test",
            "fatal: unable to access 'https://•••@a.test/x/': no\nhttp://•••@b.test",
        ),
    ] {
        assert_eq!(without_secrets(text), shown);
    }
}

#[test]
fn a_token_is_told_from_a_name() {
    let long = "0123456789abcdef0123456789abcdef01234567";
    for token in ["ghp_a1", "github_pat_a1", "glpat-a1", long] {
        assert!(is_token(token), "{token}");
    }
    let address = "somebody.with.a.very.long.name@mail.example.test";
    for name in ["me", "alice-martin", "x-access-token", "", address] {
        assert!(!is_token(name), "{name}");
    }
}

#[test]
fn addresses_without_a_secret_stay_as_they_are() {
    for text in [
        "git@example.test:team/parser.git",
        "ssh://git@example.test/parser.git",
        "https://example.test/a@b/parser.git",
        "/srv/git/parser",
    ] {
        assert_eq!(without_secrets(text), text);
    }
}

#[test]
fn a_copied_address_has_no_secret_and_still_works() {
    for (address, copied) in [
        ("https://me:secret@a.test/x.git", "https://a.test/x.git"),
        ("https://token@a.test/x.git", "https://a.test/x.git"),
        ("ssh://git:secret@a.test/x.git", "ssh://git@a.test/x.git"),
        ("git@a.test:x.git", "git@a.test:x.git"),
        ("/srv/git/x", "/srv/git/x"),
    ] {
        assert_eq!(safe_to_copy(address), copied);
    }
}

#[test]
fn a_remote_tells_its_push_address_only_when_it_differs() {
    let mut remote = Remote {
        name: "origin".into(),
        addresses: vec!["/a".into()],
        push_addresses: Vec::new(),
        default_branch: None,
    };
    assert_eq!(
        (remote.address(), remote.push_address()),
        (Some("/a"), None)
    );
    remote.push_addresses = vec!["/a".into()];
    assert_eq!(remote.push_address(), None);
    remote.push_addresses = vec!["/b".into()];
    assert_eq!(remote.push_address(), Some("/b"));
    assert!(remote.holds("origin/main") && !remote.holds("origin2/main"));
}
