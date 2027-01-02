//! The accounts on the services that host repositories: who is signed in, and with what.

use std::collections::HashMap;

use fluxio_core::{HostedRepo, Service};
use fluxio_forge::{Login, Session};
use gpui_kit::{App, AsyncApp, Global};

use crate::settings::{Settings, change_settings, settings_dir};
use crate::vault::vault;

/// Somewhere the user is signed in. The settings list these, never what proves it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    /// What the account is for, as given by `home_of`.
    pub home: String,
    /// As given by `Service::code`.
    pub service: String,
    /// The name of the account there.
    pub name: String,
}

/// What proves an account, kept in the vault.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proof {
    Token(String),
    Named { name: String, token: String },
    Browser(Session),
}

impl Proof {
    pub fn login(&self) -> Login {
        match self.clone() {
            Self::Token(token) => Login::Token(token),
            Self::Named { name, token } => Login::Named { name, token },
            Self::Browser(session) => Login::Token(session.token),
        }
    }
}

/// A server; for Azure DevOps, one organization of it, as its tokens open no more.
pub fn home_of(service: Service, repo: &HostedRepo) -> String {
    match service {
        Service::AzureDevOps => {
            let organization = repo.path.split('/').next().unwrap_or_default();
            format!("{}/{organization}", repo.server)
        }
        _ => repo.server.clone(),
    }
}

/// Fluxio as a service knows it: this is what lets it sign in through the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub service: Service,
    pub server: String,
    /// Its public name there; it opens nothing by itself.
    pub id: String,
}

/// Where Fluxio is known; everywhere else, a token does it.
#[derive(Clone, Debug, Default)]
pub struct Programs(pub Vec<Program>);

impl Global for Programs {}

pub(crate) fn program(service: Service, server: &str, cx: &App) -> Option<Program> {
    let known = &cx.try_global::<Programs>()?.0;
    let mut known = known.iter();
    known
        .find(|program| program.service == service && program.server == server)
        .cloned()
}

/// What is known until Fluxio closes: the accounts, and their proofs.
#[derive(Default)]
struct Known(HashMap<String, (Account, Proof)>);

impl Global for Known {}

fn vault_name(home: &str) -> String {
    format!("account {home}")
}

/// Every account, in the order of their addresses.
pub fn accounts(cx: &App) -> Vec<Account> {
    let mut accounts = Settings::load(&settings_dir(cx)).accounts;
    if let Some(known) = cx.try_global::<Known>() {
        accounts.retain(|account| !known.0.contains_key(&account.home));
        accounts.extend(known.0.values().map(|(account, _)| account.clone()));
    }
    accounts.sort_by(|a, b| a.home.cmp(&b.home));
    accounts
}

/// Keeps an account that the service has just known. Whether it is kept after Fluxio closes.
pub(crate) async fn add(account: Account, proof: Proof, cx: &mut AsyncApp) -> bool {
    let written = cx.update(|cx| {
        let known = &mut cx.default_global::<Known>().0;
        known.insert(account.home.clone(), (account.clone(), proof.clone()));
        let secret = serde_json::to_string(&proof).ok()?;
        Some(vault(cx)?.write(&vault_name(&account.home), &secret, cx))
    });
    let is_kept = match written {
        Some(written) => written.await,
        None => false,
    };
    cx.update(|cx| {
        // Without its proof, an account of another day is of no use.
        let change = |settings: &mut Settings| {
            settings.accounts.retain(|other| other.home != account.home);
            settings.accounts.extend(is_kept.then_some(account));
        };
        change_settings(&settings_dir(cx), change, cx);
        cx.refresh_windows();
    });
    is_kept
}

/// What proves the account of `home`, from today or from another day.
pub async fn proof(home: &str, cx: &mut AsyncApp) -> Option<Proof> {
    let read = cx.update(|cx| {
        if let Some((_, proof)) = cx.try_global::<Known>().and_then(|known| known.0.get(home)) {
            return Err(Some(proof.clone()));
        }
        let accounts = Settings::load(&settings_dir(cx)).accounts;
        let account = accounts.into_iter().find(|account| account.home == home);
        match (account, vault(cx)) {
            (Some(account), Some(vault)) => Ok((account, vault.read(&vault_name(home), cx))),
            _ => Err(None),
        }
    });
    let (account, read) = match read {
        Ok(reading) => reading,
        Err(known) => return known,
    };
    let proof: Proof = serde_json::from_str(&read.await?).ok()?;
    cx.update(|cx| {
        let known = &mut cx.default_global::<Known>().0;
        known.insert(home.to_owned(), (account, proof.clone()));
    });
    Some(proof)
}

/// Signs out: the token is forgotten everywhere.
pub fn remove(home: &str, cx: &mut App) {
    cx.default_global::<Known>().0.remove(home);
    if let Some(vault) = vault(cx) {
        vault.remove(&vault_name(home), cx).detach();
    }
    let change = |settings: &mut Settings| settings.accounts.retain(|account| account.home != home);
    change_settings(&settings_dir(cx), change, cx);
    cx.refresh_windows();
}

/// Forgets what only this session knows; the vault keeps the rest.
pub fn forget_session(cx: &mut App) {
    cx.set_global(Known::default());
}
