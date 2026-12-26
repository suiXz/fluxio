use std::path::{Path, PathBuf};

use fluxio_app::profiles::{DEFAULT, ProfileSigning, UsedProfile};
use fluxio_app::settings::Settings;
use fluxio_git::identity::Identity;
use fluxio_git::profile::RepoIdentity;
use fluxio_git::signing::SigningKind;

/// The default profile and "Work", attached to `/work`.
fn with_work() -> (Settings, u64) {
    let mut settings = Settings::default();
    let id = settings.add_profile("Work".into(), "Alice Martin".into());
    let work = settings.profile_mut(id).unwrap();
    work.email = "alice@work.example".into();
    work.folders = vec!["/work".into()];
    (settings, id)
}

fn own(name: &str, email: &str) -> RepoIdentity {
    RepoIdentity {
        identity: Identity {
            name: name.into(),
            email: email.into(),
        },
        is_own: true,
    }
}

#[test]
fn nothing_is_offered_before_a_second_profile_can_be_used() {
    let mut settings = Settings::default();
    assert!(settings.usable_profiles().is_empty());
    let id = settings.add_profile("Work".into(), "Alice".into());
    settings.profile_mut(id).unwrap().folders = vec!["/work".into()];
    assert!(settings.usable_profiles().is_empty(), "without an email");
    assert!(settings.attached_profile(Path::new("/work/a")).is_none());
    settings.profile_mut(id).unwrap().email = "a@b.c".into();
    let usable: Vec<_> = settings.usable_profiles().iter().map(|p| p.id).collect();
    assert_eq!(usable, [DEFAULT, id]);
}

#[test]
fn the_closest_folder_gives_the_profile() {
    let (mut settings, work) = with_work();
    settings.default_profile.folders = vec!["/work/mine".into()];
    let attached = |path: &str| {
        let found = settings.attached_profile(Path::new(path));
        found.map(|(profile, folder)| (profile.id, folder.to_owned()))
    };
    assert_eq!(attached("/work/site"), Some((work, "/work".into())));
    assert_eq!(
        attached("/work/mine/blog"),
        Some((DEFAULT, "/work/mine".into()))
    );
    assert_eq!(attached("/workshop/site"), None);
}

#[test]
fn a_repository_uses_the_profile_with_its_identity() {
    let (mut settings, work) = with_work();
    let repo = PathBuf::from("/work/site");
    let used = |settings: &Settings, known| settings.used_profile(&repo, &known);
    let everywhere = RepoIdentity::default();
    assert_eq!(used(&settings, everywhere), UsedProfile::Known(DEFAULT));
    let alice = || own("Alice Martin", "alice@work.example");
    assert_eq!(used(&settings, alice()), UsedProfile::Known(work));
    assert_eq!(used(&settings, own("Bob", "b@c.d")), UsedProfile::Own);

    // The same person with another key: the one chosen here.
    let mut twin = settings.profile(work).unwrap().clone();
    twin.id = settings.add_profile("Twin".into(), String::new());
    *settings.profiles.last_mut().unwrap() = twin.clone();
    settings.repo_profiles.insert(repo.clone(), twin.id);
    assert_eq!(used(&settings, alice()), UsedProfile::Known(twin.id));
    assert_eq!(settings.repos_of(twin.id), std::slice::from_ref(&repo));

    settings.remove_profile(twin.id);
    assert!(settings.repo_profiles.is_empty());
    assert_eq!(used(&settings, alice()), UsedProfile::Known(work));
}

#[test]
fn a_profile_signs_with_its_own_keys_only() {
    let (mut settings, id) = with_work();
    let config = |settings: &Settings| settings.profile(id).unwrap().config().unwrap();
    assert_eq!(config(&settings).signing.kind, None);
    let work = settings.profile_mut(id).unwrap();
    work.signing = ProfileSigning::Ssh;
    assert_eq!(config(&settings).signing.kind, None, "without a key");
    settings.profile_mut(id).unwrap().ssh_key = Some("/keys/work".into());
    let signing = config(&settings).signing;
    assert_eq!(signing.kind, Some(SigningKind::Ssh));
    assert_eq!(signing.key, "/keys/work.pub");
    assert!(signing.tags);
    settings.profile_mut(id).unwrap().signing = ProfileSigning::Gpg("ABCD".into());
    assert_eq!(config(&settings).signing.key, "ABCD");
    assert_eq!(settings.default_profile.config(), None);
}

#[test]
fn profiles_are_kept_between_launches() {
    let dir = tempfile::tempdir().unwrap();
    let (mut settings, id) = with_work();
    settings.profile_mut(id).unwrap().signing = ProfileSigning::Gpg("ABCD".into());
    settings.default_profile.label = "Home".into();
    settings.repo_profiles.insert("/work/site".into(), id);
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()), settings);
}
