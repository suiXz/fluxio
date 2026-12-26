//! Addresses of repositories, as the user types them.

use std::borrow::Cow;

/// What replaces a password or a token on screen.
pub const HIDDEN_SECRET: &str = "•••";

/// The folder a clone of `address` takes by default: the name of the repository.
pub fn folder_of_address(address: &str) -> String {
    let address = address.trim().trim_end_matches(['/', '\\']);
    let address = address.strip_suffix("/.git").unwrap_or(address);
    let last = address.rsplit(['/', ':', '\\']).next().unwrap_or(address);
    last.strip_suffix(".git").unwrap_or(last).to_owned()
}

/// Hides the passwords and tokens of every address found in `text`.
pub fn without_secrets(text: &str) -> Cow<'_, str> {
    each_user(text, hidden_user)
}

/// The address without its password or token: it can be used, and given to somebody else.
pub fn safe_to_copy(address: &str) -> Cow<'_, str> {
    each_user(address, |before, user| match user.split_once(':') {
        _ if is_web(before) => String::new(),
        Some((name, _)) => format!("{name}@"),
        None => format!("{user}@"),
    })
}

/// Whether an address holds a password: git then never asks for one.
pub fn has_password(address: &str) -> bool {
    without_secrets(address).contains(HIDDEN_SECRET)
        && address
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next()?.rsplit_once('@'))
            .is_some_and(|(user, _)| user.contains(':'))
}

/// Whether a user name is a token in fact: some servers take one in its place.
pub fn is_token(name: &str) -> bool {
    const STARTS: [&str; 8] = [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "ATATT",
    ];
    // No name is as long, but for an e-mail address.
    let is_long = name.len() >= 40 && !name.contains('@');
    is_long || STARTS.iter().any(|start| name.starts_with(start))
}

/// Rewrites the user part of every address, `@` included; `rewrite` gets the scheme and the user.
fn each_user(text: &str, rewrite: impl Fn(&str, &str) -> String) -> Cow<'_, str> {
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
                shown.push_str(&rewrite(before, user));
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

fn is_web(before: &str) -> bool {
    before.ends_with("http://") || before.ends_with("https://")
}

/// Over HTTP a token may stand for the user name, so nothing of it is kept.
fn hidden_user(before: &str, user: &str) -> String {
    match user.split_once(':') {
        _ if is_web(before) => format!("{HIDDEN_SECRET}@"),
        Some((name, _)) => format!("{name}:{HIDDEN_SECRET}@"),
        None => format!("{user}@"),
    }
}
