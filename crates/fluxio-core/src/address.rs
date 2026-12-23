//! Addresses of repositories, as the user types them.

use std::borrow::Cow;

/// What replaces a password or a token on screen.
const HIDDEN: &str = "•••";

/// The folder a clone of `address` takes by default: the name of the repository.
pub fn folder_of_address(address: &str) -> String {
    let address = address.trim().trim_end_matches(['/', '\\']);
    let address = address.strip_suffix("/.git").unwrap_or(address);
    let last = address.rsplit(['/', ':', '\\']).next().unwrap_or(address);
    last.strip_suffix(".git").unwrap_or(last).to_owned()
}

/// Hides the passwords and tokens of every address found in `text`.
pub fn without_secrets(text: &str) -> Cow<'_, str> {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        shown.push_str(before);
        let end = after
            .find(|c: char| c == '/' || c == '\'' || c == '"' || c.is_whitespace())
            .unwrap_or(after.len());
        let (authority, tail) = after.split_at(end);
        match authority.rsplit_once('@') {
            Some((user, host)) => {
                shown.push_str(&hidden_user(before, user));
                shown.push('@');
                shown.push_str(host);
            }
            None => shown.push_str(authority),
        }
        rest = tail;
    }
    if shown.is_empty() {
        return Cow::Borrowed(text);
    }
    shown.push_str(rest);
    Cow::Owned(shown)
}

/// Over HTTP a token may stand for the user name, so nothing of it is kept.
fn hidden_user(before: &str, user: &str) -> String {
    let web = before.ends_with("http://") || before.ends_with("https://");
    match user.split_once(':') {
        _ if web => HIDDEN.to_owned(),
        Some((name, _)) => format!("{name}:{HIDDEN}"),
        None => user.to_owned(),
    }
}
