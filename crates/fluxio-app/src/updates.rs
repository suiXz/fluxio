//! The next version of Fluxio: whether there is one, and how far its installation has come.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fluxio_core::Timestamp;
use fluxio_update::download::{clean, download};
use fluxio_update::release::this_system;
use fluxio_update::signature::PublicKey;
use fluxio_update::{Installation, Obstacle, Ready, Release, Source, UpdateError, Version};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui_kit::{App, Context, Entity, Global, Task, prelude::*};
use rust_i18n::t;

use crate::model::format::{now_seconds, relative_date};
use crate::settings::{Settings, UpdateMode, change_settings, settings_dir};

/// Where the versions are published.
pub const ADDRESS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
/// What recognizes the updates of Fluxio; empty until its owner has made the key that signs them.
const KEY: &str = include_str!("../update-key.txt");

/// Time between two searches that Fluxio does by itself, in seconds.
const DAY: i64 = 24 * 60 * 60;
/// Fluxio opens first.
const FIRST_LOOK: Duration = Duration::from_secs(20);
/// How often Fluxio looks whether a day has passed, or tries again without a network.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
/// Time the message about the new version stays.
const TOLD_FOR: Duration = Duration::from_secs(30);

/// What depends on the computer, on the build, and on the test.
#[derive(Clone, Debug)]
pub struct Place {
    /// `None` when this build has no key to recognize what is published.
    pub source: Option<Source>,
    /// How this program was installed; `None` when it was built from the sources.
    pub installation: Option<Installation>,
    pub system: String,
    /// Where the files are received.
    pub downloads: PathBuf,
    pub now: Version,
}

impl Place {
    /// For the program that runs; `app_image` is the AppImage it is in.
    pub fn here(app_image: Option<PathBuf>, downloads: PathBuf) -> Self {
        // A trial build has a server and a key of its own.
        let address = option_env!("FLUXIO_UPDATE_ADDRESS").unwrap_or(ADDRESS);
        let key = option_env!("FLUXIO_UPDATE_KEY").unwrap_or(KEY);
        let source = PublicKey::read(key.trim()).map(|key| Source::new(address, key));
        // Only what is published replaces itself: `make install` gives an app of the same shape.
        let is_published = option_env!("FLUXIO_RELEASE").is_some();
        let program = std::env::current_exe().ok().filter(|_| is_published);
        let installation =
            program.and_then(|program| Installation::find(&program, app_image.as_deref()));
        Self {
            source,
            installation,
            system: this_system(),
            downloads,
            now: this_version(),
        }
    }
}

pub fn this_version() -> Version {
    let version = env!("CARGO_PKG_VERSION").parse();
    version.expect("the version of a package is three numbers")
}

/// The page of a version, with its notes and its files.
pub fn page_of(version: Version) -> String {
    format!("{ADDRESS}/tag/v{version}")
}

/// How the version that was found can be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Fluxio does it all.
    Alone,
    /// The user has to download it and put it in place.
    ByHand(Obstacle),
    /// The user builds it.
    Sources,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// This build cannot recognize an update.
    NoKey,
    Unreachable,
    /// What came is not what was published.
    Refused,
    Disk(String),
}

impl From<UpdateError> for Failure {
    fn from(error: UpdateError) -> Self {
        match error {
            UpdateError::Unreachable(_) => Failure::Unreachable,
            UpdateError::NotGenuine(_) => Failure::Refused,
            other => Failure::Disk(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing was asked yet.
    Idle,
    Searching,
    UpToDate,
    Found(Release, Way),
    /// How many bytes have come.
    Downloading(Release, u64),
    /// It takes the place of this version when Fluxio quits.
    Ready(Release, Ready),
    /// The version is there when it was known already.
    Failed(Failure, Option<Release>),
}

pub struct Updates {
    place: Place,
    step: Step,
    /// A version has just become ready, and the user has not said when to restart.
    asks: bool,
    /// Fluxio opens again once it has quit.
    reopens: bool,
    stop: Arc<AtomicBool>,
    search: Option<Task<()>>,
    /// Kept after a stop: the next download waits for the end of this one.
    download: Option<Task<()>>,
    /// This version runs for the first time, after another one.
    installed: Option<Version>,
    _daily: Task<()>,
}

/// When a version was last looked for, in words; `None` when it never was.
pub fn last_check_text(cx: &App) -> Option<String> {
    let checked = Settings::load(&settings_dir(cx)).update_checked?;
    let time = Timestamp {
        seconds: checked,
        offset_minutes: 0,
    };
    let ago = relative_date(time, now_seconds());
    Some(t!("update.last_check", ago = ago).into_owned())
}

/// Before this version, `Tell` was the choice at first, and it is in the settings of everyone.
const AUTOMATIC_SINCE: Version = Version(1, 1, 0);

/// Remembers the version that runs, and says whether it has just taken the place of an older one.
fn first_run(now: Version, cx: &mut App) -> bool {
    let mut is_new = false;
    let change = |settings: &mut Settings| {
        let last = settings.last_version.replace(now.to_string());
        let last = last.and_then(|last| last.parse::<Version>().ok());
        is_new = last.is_some_and(|last| last < now);
        let was_told = last.is_some_and(|last| last < AUTOMATIC_SINCE);
        if was_told && now >= AUTOMATIC_SINCE && settings.updates == UpdateMode::Tell {
            settings.updates = UpdateMode::default();
        }
    };
    change_settings(&settings_dir(cx), change, cx);
    is_new
}

struct Current(Entity<Updates>);

impl Global for Current {}

/// None in the tests that are not about it.
pub fn updates(cx: &App) -> Option<Entity<Updates>> {
    cx.try_global::<Current>().map(|current| current.0.clone())
}

/// Called once, at launch: what an update left behind is removed, and the next one is installed when
/// Fluxio quits.
pub fn start(place: Place, cx: &mut App) -> Entity<Updates> {
    let updates = cx.new(|cx| Updates::new(place, cx));
    cx.set_global(Current(updates.clone()));
    let quitting = updates.clone();
    cx.on_app_quit(move |cx| {
        quitting.update(cx, |updates, _| updates.install());
        async {}
    })
    .detach();
    updates
}

impl Updates {
    fn new(place: Place, cx: &mut Context<Self>) -> Self {
        let installation = place.installation.clone();
        let tidied = cx.background_spawn(async move {
            if let Some(installation) = installation {
                installation.tidy();
            }
        });
        let installed = first_run(place.now, cx).then_some(place.now);
        if installed.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TOLD_FOR).await;
                let _ = this.update(cx, |updates: &mut Self, cx| updates.forget_installed(cx));
            })
            .detach();
        }
        let daily = cx.spawn(async move |this, cx| {
            let mut pause = FIRST_LOOK;
            loop {
                cx.background_executor().timer(pause).await;
                pause = LOOK_EVERY;
                if this.update(cx, Self::look_daily).is_err() {
                    return;
                }
            }
        });
        Self {
            installed,
            _daily: daily,
            place,
            step: Step::Idle,
            asks: false,
            reopens: false,
            stop: Arc::default(),
            search: None,
            download: Some(tidied),
        }
    }

    pub fn step(&self) -> &Step {
        &self.step
    }

    pub fn now(&self) -> Version {
        self.place.now
    }

    /// The version that is about to be installed.
    pub fn ready(&self) -> Option<Version> {
        match &self.step {
            Step::Ready(release, _) => Some(release.version),
            _ => None,
        }
    }

    /// The version to ask about: restart now, or later?
    pub fn asks(&self) -> Option<Version> {
        self.ready().filter(|_| self.asks)
    }

    /// The question is not asked again; the version is installed when Fluxio quits.
    pub fn stop_asking(&mut self, cx: &mut Context<Self>) {
        self.asks = false;
        cx.notify();
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.asks = matches!(step, Step::Ready(..));
        self.step = step;
        cx.notify();
    }

    /// Asks for the last version, unless one is already on its way.
    pub fn search(&mut self, cx: &mut Context<Self>) {
        if let Step::Searching | Step::Downloading(..) | Step::Ready(..) = self.step {
            return;
        }
        let Some(source) = self.place.source.clone() else {
            return self.go(Step::Failed(Failure::NoKey, None), cx);
        };
        self.go(Step::Searching, cx);
        let found = self.find(source, cx);
        self.search = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |updates, cx| match found {
                Ok(found) => updates.found(found, cx),
                Err(error) => updates.go(Step::Failed(error.into(), None), cx),
            });
        }));
    }

    /// Looks for a version when a day has passed, if the user wants it: not before the end of the first
    /// launch, where they choose. Only a version is told: a
    /// failure is tried again later.
    pub fn look_daily(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::load(&settings_dir(cx));
        // A clock set back does not stop the searches.
        let is_recent = |checked: i64| (0..DAY).contains(&(now_seconds() - checked));
        let is_busy = matches!(
            self.step,
            Step::Searching | Step::Downloading(..) | Step::Ready(..)
        );
        if is_busy
            || !settings.welcomed
            || settings.updates == UpdateMode::Manual
            || settings.update_checked.is_some_and(is_recent)
        {
            return;
        }
        let Some(source) = self.place.source.clone() else {
            return;
        };
        let found = self.find(source, cx);
        self.search = Some(cx.spawn(async move |this, cx| {
            if let Ok(found) = found.await {
                let _ = this.update(cx, |updates, cx| updates.found_alone(found, cx));
            }
        }));
    }

    /// Nobody asked for this version: one that the user skipped is not told.
    fn found_alone(&mut self, found: Step, cx: &mut Context<Self>) {
        match is_skipped(&found, cx) {
            true => {
                remember_search(cx);
                self.go(Step::Idle, cx);
            }
            false => self.found(found, cx),
        }
    }

    /// Tells what was found, and receives it when the user wants all the versions.
    fn found(&mut self, found: Step, cx: &mut Context<Self>) {
        remember_search(cx);
        let is_wanted = Settings::load(&settings_dir(cx)).updates == UpdateMode::Automatic
            && !is_skipped(&found, cx);
        self.go(found, cx);
        if is_wanted {
            self.download(cx);
        }
    }

    /// Never tells about the version that was found again, unless the user asks.
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        if let Step::Found(release, _) = &self.step {
            let version = release.version.to_string();
            let skip = |settings: &mut Settings| settings.update_skipped = Some(version);
            change_settings(&settings_dir(cx), skip, cx);
            self.go(Step::Idle, cx);
        }
    }

    /// The version that has just been installed, for as long as it is worth saying.
    pub fn installed(&self) -> Option<Version> {
        self.installed
    }

    pub fn forget_installed(&mut self, cx: &mut Context<Self>) {
        self.installed = None;
        cx.notify();
    }

    /// Asks the server for the last version, and looks how it could be installed.
    fn find(&self, source: Source, cx: &mut Context<Self>) -> Task<Result<Step, UpdateError>> {
        let (installation, system) = (self.place.installation.clone(), self.place.system.clone());
        let now = self.place.now;
        cx.background_spawn(async move {
            let release = source.latest()?;
            if release.version <= now {
                return Ok(Step::UpToDate);
            }
            let way = match installation {
                Some(_) if release.file(&system).is_err() => Way::Sources,
                Some(installation) => match installation.obstacle() {
                    Some(obstacle) => Way::ByHand(obstacle),
                    None => Way::Alone,
                },
                None => Way::Sources,
            };
            Ok(Step::Found(release, way))
        })
    }

    /// Forgets the search in progress.
    pub fn stop_search(&mut self, cx: &mut Context<Self>) {
        if self.step == Step::Searching {
            self.search = None;
            self.go(Step::Idle, cx);
        }
    }

    /// Does again what failed.
    pub fn try_again(&mut self, cx: &mut Context<Self>) {
        match &self.step {
            Step::Failed(_, Some(release)) => {
                let release = release.clone();
                self.go(Step::Found(release, Way::Alone), cx);
                self.download(cx);
            }
            _ => self.search(cx),
        }
    }

    /// Size of the file of this version.
    pub fn size(&self, release: &Release) -> u64 {
        release.file(&self.place.system).map_or(0, |file| file.size)
    }

    /// Receives the version that was found, and makes it ready to take the place of this one.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let (Step::Found(release, Way::Alone), Some(source), Some(installation)) = (
            &self.step,
            self.place.source.clone(),
            self.place.installation.clone(),
        ) else {
            return;
        };
        let release = release.clone();
        let place = self.place.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        let before = self.download.take();
        let (heard, mut news) = unbounded();
        let (asked, stopped) = (release.clone(), stop.clone());
        let ready = cx.background_spawn(async move {
            if let Some(before) = before {
                before.await;
            }
            let (folder, percent) = (&place.downloads, percent_of(&asked, &place.system));
            let mut last = None;
            let tell = |done: u64| {
                // More would only draw the same thing again.
                if last.replace(percent(done)) != Some(percent(done)) {
                    let _ = heard.unbounded_send(done);
                }
            };
            let file = download(&source, &asked, &place.system, folder, &stopped, tell)?;
            clean(folder, Some(&file));
            if stopped.load(Ordering::Relaxed) {
                return Err(UpdateError::Stopped);
            }
            installation.prepare(&file, place.now, asked.version)
        });
        self.go(Step::Downloading(release.clone(), 0), cx);
        self.download = Some(cx.spawn(async move |this, cx| {
            while let Some(done) = news.next().await {
                let _ = this.update(cx, |updates, cx| match &mut updates.step {
                    Step::Downloading(_, so_far) if !stop.load(Ordering::Relaxed) => {
                        *so_far = done;
                        cx.notify();
                    }
                    _ => {}
                });
            }
            let ready = ready.await;
            let _ = this.update(cx, |updates, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let step = match ready {
                    Ok(ready) => Step::Ready(release, ready),
                    Err(error) => Step::Failed(error.into(), Some(release)),
                };
                updates.go(step, cx);
            });
        }));
    }

    pub fn stop_download(&mut self, cx: &mut Context<Self>) {
        if let Step::Downloading(release, _) = &self.step {
            let release = release.clone();
            self.stop.store(true, Ordering::Relaxed);
            self.go(Step::Found(release, Way::Alone), cx);
        }
    }

    pub fn reopens(&self) -> bool {
        self.reopens
    }

    /// Fluxio is about to quit, and has to come back.
    pub fn reopen_after(&mut self) {
        self.reopens = true;
    }

    /// Puts the new version in place, if one is ready. Fluxio has no window left to tell a failure:
    /// the version in use stays, and finds the other one again.
    fn install(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Step::Ready(_, ready) = &self.step {
            let _ = ready.install(self.reopens);
        }
    }
}

fn is_skipped(found: &Step, cx: &App) -> bool {
    let skipped = Settings::load(&settings_dir(cx)).update_skipped;
    match found {
        Step::Found(release, _) => skipped == Some(release.version.to_string()),
        _ => false,
    }
}

fn remember_search(cx: &mut App) {
    let now = Some(now_seconds());
    change_settings(
        &settings_dir(cx),
        |settings| settings.update_checked = now,
        cx,
    );
}

/// What part of the file has come, out of a hundred.
fn percent_of(release: &Release, system: &str) -> impl Fn(u64) -> u64 + use<> {
    let size = release.file(system).map_or(1, |file| file.size.max(1));
    move |done| done * 100 / size
}
