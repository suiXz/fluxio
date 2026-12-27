//! The next version of Fluxio: whether there is one, and how far its installation has come.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_update::download::{clean, download};
use fluxio_update::release::this_system;
use fluxio_update::signature::PublicKey;
use fluxio_update::{Installation, Obstacle, Ready, Release, Source, UpdateError, Version};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui_kit::{App, Context, Entity, Global, Task, prelude::*};

/// Where the versions are published.
pub const ADDRESS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
/// What recognizes the updates of Fluxio; empty until its owner has made the key that signs them.
const KEY: &str = include_str!("../update-key.txt");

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
    /// Fluxio opens again once it has quit.
    reopens: bool,
    stop: Arc<AtomicBool>,
    search: Option<Task<()>>,
    /// Kept after a stop: the next download waits for the end of this one.
    download: Option<Task<()>>,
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
        Self {
            place,
            step: Step::Idle,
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

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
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
        let (installation, system) = (self.place.installation.clone(), self.place.system.clone());
        let now = self.place.now;
        let found = cx.background_spawn(async move {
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
            Ok::<_, UpdateError>(Step::Found(release, way))
        });
        self.search = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            let step = found.unwrap_or_else(|error| Step::Failed(error.into(), None));
            let _ = this.update(cx, |updates, cx| updates.go(step, cx));
        }));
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

/// What part of the file has come, out of a hundred.
fn percent_of(release: &Release, system: &str) -> impl Fn(u64) -> u64 + use<> {
    let size = release.file(system).map_or(1, |file| file.size.max(1));
    move |done| done * 100 / size
}
