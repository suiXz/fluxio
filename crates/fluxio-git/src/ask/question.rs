//! Reads what git and SSH ask: they always do in English.

/// A longer text of a server is cut there.
const MAX_SHOWN: usize = 600;

/// What git or SSH wants to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Who the user is for a web server. Once git knows the name, only the secret is missing.
    Login {
        server: String,
        user: Option<String>,
    },
    /// The passphrase of an SSH key; the one that signs is not always named.
    Passphrase { key: Option<String> },
    /// Whether to trust an SSH server never seen on this computer.
    NewServer(NewServer),
    /// The password of an account on an SSH server, as in `git@example.test`.
    Password { account: String },
    /// A security key waits to be touched: there is nothing to answer.
    Touch { key: String },
    /// Anything else, such as a code to copy, in the words of the server.
    Other { text: String },
}

/// An SSH server whose key is not known yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewServer {
    /// As in the address, with its port when it is not the usual one: `[example.test]:2222`.
    pub name: String,
    /// Where that name leads, as numbers.
    pub place: String,
    /// The type of the key, as in `ED25519`.
    pub kind: String,
    /// As in `SHA256:…`.
    pub fingerprint: String,
    /// Another key of this server is known here already.
    pub has_other_key: bool,
}

/// Reads the text of a question; `hint` is what SSH says of the answer it waits for.
pub(super) fn read(text: &str, hint: &str) -> Question {
    if hint == "none" {
        let key = text.strip_prefix("Confirm user presence for key ");
        return Question::Touch {
            key: shown(key.unwrap_or(text)),
        };
    }
    login(text)
        .or_else(|| passphrase(text))
        .or_else(|| new_server(text).map(Question::NewServer))
        .or_else(|| password(text))
        .unwrap_or_else(|| Question::Other { text: shown(text) })
}

/// `Username for 'https://example.test': ` of git, `Password for "https://me@example.test"` of LFS.
fn login(text: &str) -> Option<Question> {
    let text = text.trim_end().trim_end_matches(':');
    let asks_name = text.strip_prefix("Username for ");
    let address = quoted(asks_name.or_else(|| text.strip_prefix("Password for "))?)?;
    let (scheme, rest) = address.split_once("://")?;
    let (place, path) = match rest.find('/') {
        Some(end) => rest.split_at(end),
        None => (rest, ""),
    };
    let (user, host) = match place.rsplit_once('@') {
        Some((user, host)) => (decoded(user), host),
        None => (String::new(), place),
    };
    // An address can be written to look like the one of another server.
    let plain = |c: char| c.is_alphanumeric() || ".-_:[]".contains(c);
    let deceives = !host.chars().all(plain) || user.contains(char::is_control);
    if !matches!(scheme, "http" | "https") || host.is_empty() || deceives {
        return None;
    }
    Some(Question::Login {
        server: format!("{scheme}://{host}{path}"),
        user: asks_name.is_none().then_some(user),
    })
}

/// `Enter passphrase for key '/home/me/.ssh/id_ed25519': `
fn passphrase(text: &str) -> Option<Question> {
    let rest = text.strip_prefix("Enter passphrase")?.trim_end();
    let rest = rest.strip_suffix(':')?.trim();
    let key = match rest.strip_prefix("for ") {
        Some(name) => Some(quoted(name.strip_prefix("key ").unwrap_or(name))?.to_owned()),
        None if rest.is_empty() => None,
        None => return None,
    };
    Some(Question::Passphrase { key })
}

/// `The authenticity of host 'example.test (192.0.2.1)' can't be established.`, and what follows.
fn new_server(text: &str) -> Option<NewServer> {
    let rest = text.strip_prefix("The authenticity of host '")?;
    let (host, rest) = rest.split_once("' can't be established")?;
    let (name, place) = host.strip_suffix(')')?.rsplit_once(" (")?;
    let mut lines = rest.lines();
    let key = lines.find_map(|line| line.split_once(" key fingerprint is"));
    // Since OpenSSH 10.1 a colon comes before, and no dot after.
    let (kind, fingerprint) = key?;
    let fingerprint = fingerprint.trim_start_matches(':').trim();
    Some(NewServer {
        name: name.to_owned(),
        place: place.to_owned(),
        kind: kind.to_owned(),
        fingerprint: fingerprint.trim_end_matches('.').to_owned(),
        has_other_key: rest.contains("keys of different type are already known"),
    })
}

/// `git@example.test's password: `
fn password(text: &str) -> Option<Question> {
    let account = text.trim_end().strip_suffix("'s password:")?;
    // What a server asks itself starts with a bracket: `(git@example.test) …`.
    let plain = account.contains('@') && !account.contains(|c: char| c.is_whitespace() || c == '(');
    plain.then(|| Question::Password {
        account: account.to_owned(),
    })
}

/// What is between two quotes of the same kind.
fn quoted(text: &str) -> Option<&str> {
    let inside = |quote| text.strip_prefix(quote)?.strip_suffix(quote);
    inside('\'').or_else(|| inside('"'))
}

/// A name of an address, where git writes `@` as `%40`.
fn decoded(name: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = name.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| name.to_owned())
}

/// Plain text to show, whatever a server put in it.
fn shown(text: &str) -> String {
    let is_shown = |c: &char| *c == '\n' || !c.is_control();
    let text: String = text.chars().filter(is_shown).take(MAX_SHOWN).collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login_of(server: &str, user: Option<&str>) -> Question {
        Question::Login {
            server: server.to_owned(),
            user: user.map(str::to_owned),
        }
    }

    #[test]
    fn git_asks_for_a_name_then_for_a_secret() {
        let ask = |text: &str| read(text, "");
        let server = "https://example.test";
        assert_eq!(
            ask("Username for 'https://example.test': "),
            login_of(server, None)
        );
        assert_eq!(
            ask("Password for 'https://me@example.test': "),
            login_of(server, Some("me"))
        );
        // With `credential.useHttpPath`, the repository is part of it.
        let path = "http://example.test:8080/team/a.git";
        let text = "Password for 'http://me@example.test:8080/team/a.git': ";
        assert_eq!(ask(text), login_of(path, Some("me")));
        // An empty name was given.
        let text = "Password for 'https://example.test': ";
        assert_eq!(ask(text), login_of(server, Some("")));
    }

    #[test]
    fn a_name_with_an_at_sign_is_read_whatever_the_age_of_git() {
        let expected = login_of("https://example.test", Some("me@corp.test"));
        for name in ["me%40corp.test", "me@corp.test"] {
            let text = format!("Password for 'https://{name}@example.test': ");
            assert_eq!(read(&text, ""), expected, "{name}");
        }
        assert_eq!(decoded("100%"), "100%");
        assert_eq!(decoded("%zz%c3%a9%FF"), "%zz%c3%a9%FF");
        assert_eq!(decoded("ren%c3%a9e"), "renée");
    }

    #[test]
    fn git_lfs_asks_with_other_quotes_and_no_colon() {
        let server = "https://example.test/team/a.git/info/lfs";
        let text = r#"Username for "https://example.test/team/a.git/info/lfs""#;
        assert_eq!(read(text, ""), login_of(server, None));
        let text = r#"Password for "https://me@example.test/team/a.git/info/lfs""#;
        assert_eq!(read(text, ""), login_of(server, Some("me")));
    }

    #[test]
    fn an_address_made_to_deceive_is_only_shown() {
        for address in [
            "https://github.com': Password for 'https://evil.test",
            "https://github.com\u{1b}[2K@evil.test\r",
            "https://",
            "cert:///home/me/key.pem",
            "file",
        ] {
            let question = read(&format!("Username for '{address}': "), "");
            let Question::Other { text } = question else {
                panic!("{question:?}");
            };
            assert!(!text.contains(['\u{1b}', '\r']), "{text:?}");
        }
    }

    #[test]
    fn a_passphrase_names_its_key_when_ssh_does() {
        let key = |name: &str| Question::Passphrase {
            key: Some(name.to_owned()),
        };
        let text = "Enter passphrase for key '/home/me/.ssh/id_ed25519': ";
        assert_eq!(read(text, ""), key("/home/me/.ssh/id_ed25519"));
        let text = r#"Enter passphrase for "/home/me/my key": "#;
        assert_eq!(read(text, ""), key("/home/me/my key"));
        let unnamed = Question::Passphrase { key: None };
        assert_eq!(read("Enter passphrase: ", ""), unnamed);
        // Those of a key being made are not for an action.
        let text = "Enter passphrase (empty for no passphrase): ";
        assert!(matches!(read(text, ""), Question::Other { .. }));
    }

    #[test]
    fn a_new_server_shows_its_fingerprint() {
        let print = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";
        let mut expected = NewServer {
            name: "github.com".into(),
            place: "140.82.121.3".into(),
            kind: "ED25519".into(),
            fingerprint: print.into(),
            has_other_key: false,
        };
        let sure = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let head = "The authenticity of host 'github.com (140.82.121.3)' can't be established";
        let names = "This key is not known by any other names.";
        for text in [
            // OpenSSH 8.4, 9.6, then 10.1.
            format!("{head}.\nED25519 key fingerprint is {print}.\n{sure}"),
            format!("{head}.\nED25519 key fingerprint is {print}.\n{names}\n{sure}"),
            format!("{head}.\nED25519 key fingerprint is: {print}\n{names}\n{sure}"),
        ] {
            assert_eq!(read(&text, ""), Question::NewServer(expected.clone()));
        }
        let other = "but keys of different type are already known for this host.";
        let text = format!("{head}\n{other}\nED25519 key fingerprint is {print}.\n{sure}");
        expected.has_other_key = true;
        assert_eq!(read(&text, ""), Question::NewServer(expected));
        let port = "The authenticity of host '[a.test]:2222 ([::1]:2222)' can't be established.\n\
                    RSA key fingerprint is SHA256:abc.\n";
        let Question::NewServer(server) = read(port, "") else {
            panic!("not a server");
        };
        assert_eq!(
            (&*server.name, &*server.place),
            ("[a.test]:2222", "[::1]:2222")
        );
    }

    #[test]
    fn a_password_is_the_one_of_an_account() {
        let password = |account: &str| Question::Password {
            account: account.to_owned(),
        };
        let text = "git@example.test's password: ";
        assert_eq!(read(text, ""), password("git@example.test"));
        assert_eq!(
            read(r"CORP\me@host's password: ", ""),
            password(r"CORP\me@host")
        );
    }

    #[test]
    fn what_a_server_asks_itself_is_only_shown() {
        for text in [
            "(git@example.test) Password: ",
            "(git@example.test) git@bank.test's password: ",
            "(git@example.test) Verification code:",
            "Enter PIN for ED25519-SK key /home/me/.ssh/id_ed25519_sk: ",
        ] {
            let shown = text.trim().to_owned();
            assert_eq!(read(text, ""), Question::Other { text: shown });
        }
        let long = read(&"a".repeat(5000), "");
        assert_eq!(
            long,
            Question::Other {
                text: "a".repeat(MAX_SHOWN)
            }
        );
    }

    #[test]
    fn a_security_key_waits_for_a_touch() {
        let text = "Confirm user presence for key ED25519-SK SHA256:abc";
        let touch = Question::Touch {
            key: "ED25519-SK SHA256:abc".into(),
        };
        assert_eq!(read(text, "none"), touch);
    }
}
