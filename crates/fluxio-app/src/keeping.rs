//! What the user typed for servers and keys: kept until Fluxio closes, or longer in the vault.

use fluxio_core::is_token;
use fluxio_git::ask::{Answer, Question};
use gpui_kit::{App, AsyncApp, Global};

use crate::settings::{Settings, change_settings, settings_dir};
use crate::vault::vault;

/// What a secret opens. The settings list these, never the secrets.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Place {
    /// An account on a web server.
    Login { server: String, user: String },
    /// An account on an SSH server, as in `git@example.test`.
    Password { account: String },
    /// The file of an SSH key.
    Key { path: String },
}

impl Place {
    /// What an answer opens; `None` when it must not be kept, such as a code.
    pub fn of(question: &Question, answer: &Answer) -> Option<(Self, String)> {
        Some(match (question, answer) {
            (Question::Login { server, .. }, Answer::Login { user, secret }) => {
                // Some servers take a token in place of a name, which would show in the settings.
                if is_token(user) {
                    return None;
                }
                let (server, user) = (server.clone(), user.clone());
                (Place::Login { server, user }, secret.clone())
            }
            (Question::Password { account }, Answer::Text(secret)) => {
                let account = account.clone();
                (Place::Password { account }, secret.clone())
            }
            (Question::Passphrase { key: Some(path) }, Answer::Text(secret)) => {
                (Place::Key { path: path.clone() }, secret.clone())
            }
            _ => return None,
        })
    }

    /// Whether a secret kept there answers the question.
    fn answers(&self, question: &Question) -> bool {
        match (self, question) {
            (
                Place::Login { server, user },
                Question::Login {
                    server: asked,
                    user: name,
                },
            ) => server == asked && name.as_ref().is_none_or(|name| name == user),
            (Place::Password { account }, Question::Password { account: asked }) => {
                account == asked
            }
            (Place::Key { path }, Question::Passphrase { key: Some(asked) }) => path == asked,
            _ => false,
        }
    }

    fn answer(&self, secret: String) -> Answer {
        match self {
            Place::Login { user, .. } => Answer::Login {
                user: user.clone(),
                secret,
            },
            _ => Answer::Text(secret),
        }
    }

    /// Its name in the vault.
    fn name(&self) -> String {
        match self {
            Place::Login { server, user } => format!("{server} {user}"),
            Place::Password { account } => format!("ssh {account}"),
            Place::Key { path } => format!("key {path}"),
        }
    }
}

/// The secrets known until Fluxio closes.
#[derive(Default)]
struct Known(Vec<(Place, String)>);

impl Global for Known {}

/// Forgets what only this session knows; the vault keeps the rest.
pub fn forget_session(cx: &mut App) {
    cx.set_global(Known::default());
}

fn kept_places(cx: &App) -> Vec<Place> {
    Settings::load(&settings_dir(cx)).kept_logins
}

/// The answer the user gave another day, or earlier today.
pub(crate) async fn recall(question: &Question, cx: &mut AsyncApp) -> Option<Answer> {
    let (known, kept) = cx.update(|cx| {
        let known = cx.try_global::<Known>().and_then(|known| {
            let mut known = known.0.iter();
            let (place, secret) = known.find(|(place, _)| place.answers(question))?;
            Some(place.answer(secret.clone()))
        });
        let mut places = kept_places(cx).into_iter();
        let kept = places.find(|place| place.answers(question));
        let read = kept.and_then(|place| Some((vault(cx)?.read(&place.name(), cx), place)));
        (known, read)
    });
    if known.is_some() {
        return known;
    }
    let (secret, place) = kept?;
    Some(place.answer(secret.await?))
}

/// Keeps a secret that has just worked, in the vault too when the user wants it `for_long`.
pub(crate) async fn keep(place: Place, secret: String, for_long: bool, cx: &mut AsyncApp) {
    let written = cx.update(|cx| {
        let known = &mut cx.default_global::<Known>().0;
        known.retain(|(other, _)| *other != place);
        known.push((place.clone(), secret.clone()));
        let vault = vault(cx).filter(|_| for_long)?;
        Some(vault.write(&place.name(), &secret, cx))
    });
    if let Some(written) = written
        && written.await
    {
        cx.update(|cx| {
            let add = |settings: &mut Settings| {
                if !settings.kept_logins.contains(&place) {
                    settings.kept_logins.push(place);
                }
            };
            change_settings(&settings_dir(cx), add, cx);
            cx.refresh_windows();
        });
    }
}

/// Forgets every secret for which `is_gone` is true.
pub(crate) fn forget(is_gone: impl Fn(&Place) -> bool, cx: &mut App) {
    let known = &mut cx.default_global::<Known>().0;
    known.retain(|(place, _)| !is_gone(place));
    for place in kept_places(cx).iter().filter(|place| is_gone(place)) {
        if let Some(vault) = vault(cx) {
            vault.remove(&place.name(), cx).detach();
        }
    }
    let remove = |settings: &mut Settings| settings.kept_logins.retain(|place| !is_gone(place));
    change_settings(&settings_dir(cx), remove, cx);
}

/// Forgets the secrets that a server or a key has just refused.
pub(crate) fn forget_answers(question: &Question, cx: &mut App) {
    forget(|place| place.answers(question), cx);
}

/// Forgets the logins that open the repository at `address`.
pub(crate) fn forget_logins(address: &str, cx: &mut App) {
    let is_there = |server: &str| {
        let rest = address.strip_prefix(server);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    forget(
        |place| matches!(place, Place::Login { server, .. } if is_there(server)),
        cx,
    );
}
