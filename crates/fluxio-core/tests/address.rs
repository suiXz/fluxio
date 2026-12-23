use fluxio_core::{folder_of_address, without_secrets};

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
