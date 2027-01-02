//! The open pull requests of a repository: when they are read, and what is known of each.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fluxio_core::{Check, CheckState, Forge, ForgeError, HostedRepo, PullRequest, Service};
use fluxio_forge::Login;
use gpui_kit::{App, AppContext, Context, Entity, Subscription, Task, Window};

use super::sign_in::{Closed, SignIn};
use crate::accounts::{self, Account, home_of};
use crate::model::pull_list::{
    PullMark, has_text, hosted, main_remote, marks, mine_first, number_text, place_of, rank,
};
use crate::model::ref_tree::{PanelRow, PullNote, SectionKind};
use crate::settings::{Settings, settings_dir};
use crate::ui::repo_view::RepoView;
use crate::ui::workspace::is_out_of_sight;

/// The shortest time between two readings that nobody asked for.
const PAUSE: Duration = Duration::from_secs(10);
/// How often the checks that run are looked at, while the user can see them.
const WATCH: Duration = Duration::from_secs(60);
/// Pull requests whose checks are asked for at the same time.
const AT_ONCE: usize = 4;

/// Where the pull requests are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) struct Place {
    /// `None` on a server that only the user knows.
    pub(super) service: Option<Service>,
    pub(super) repo: HostedRepo,
}

/// The checks of one commit.
struct Known {
    commit: String,
    /// All of them, `None` when the list of the pull requests said enough.
    checks: Result<Vec<Check>, ForgeError>,
}

impl Known {
    fn state(&self) -> CheckState {
        match &self.checks {
            Ok(checks) => CheckState::of_all(checks.iter().map(|check| check.state)),
            Err(_) => CheckState::Hidden,
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Pulls {
    place: Option<Place>,
    account: Option<Account>,
    /// The client, with the login it was made for.
    forge: Option<(Login, Arc<dyn Forge>)>,
    pub(super) shown: Vec<PullRequest>,
    pub(super) has_more: bool,
    /// Whether the service has answered once.
    is_known: bool,
    pub(super) failure: Option<ForgeError>,
    known: HashMap<u64, Known>,
    /// The pull requests whose checks wait for their turn.
    queue: VecDeque<u64>,
    asking: HashSet<u64>,
    marks: HashMap<String, PullMark>,
    /// The remote branches at the last reading: when they move, so may the pull requests.
    branches: Vec<(String, String)>,
    pub(super) selected: Option<u64>,
    read_at: Option<Instant>,
    _reading: Option<Task<()>>,
    _watch: Option<Task<()>>,
    pub(in crate::ui) card: Option<(Entity<SignIn>, Subscription)>,
}

impl Pulls {
    pub(super) fn service(&self) -> Option<Service> {
        self.place.as_ref()?.service
    }

    /// The server of the repository.
    pub(super) fn server(&self) -> Option<String> {
        Some(self.place.as_ref()?.repo.server.clone())
    }

    /// Whether `repo` is the one that receives the pull requests.
    pub(super) fn is_here(&self, repo: &str) -> bool {
        let place = self.place.as_ref();
        place.is_some_and(|place| place.repo.path.eq_ignore_ascii_case(repo))
    }

    pub(super) fn number(&self, number: u64) -> String {
        number_text(self.service().unwrap_or(Service::GitHub), number)
    }

    pub(super) fn get(&self, number: u64) -> Option<&PullRequest> {
        self.shown.iter().find(|pull| pull.number == number)
    }

    /// The user looks at something else.
    pub(in crate::ui) fn leave(&mut self) {
        self.selected = None;
    }

    fn known(&self, pull: &PullRequest) -> Option<&Known> {
        let known = self.known.get(&pull.number)?;
        (known.commit == pull.source.commit).then_some(known)
    }

    /// What its checks say together; `None` while nobody knows.
    pub(super) fn state(&self, pull: &PullRequest) -> Option<CheckState> {
        pull.checks.or_else(|| Some(self.known(pull)?.state()))
    }

    /// Every check of the selected pull request, what needs a look first.
    pub(super) fn checks(&self, pull: &PullRequest) -> Option<&Result<Vec<Check>, ForgeError>> {
        Some(&self.known(pull)?.checks)
    }

    /// Its page on the web, which lists them all.
    pub(super) fn page(&self) -> Option<String> {
        let place = self.place.as_ref()?;
        let list = match place.service? {
            Service::GitHub | Service::Gitea => "pulls",
            Service::GitLab => "-/merge_requests",
            Service::Bitbucket => "pull-requests",
            Service::AzureDevOps => {
                let (project, name) = place.repo.path.rsplit_once('/')?;
                let server = &place.repo.server;
                return Some(format!("{server}/{project}/_git/{name}/pullrequests"));
            }
        };
        Some(format!("{}/{}/{list}", place.repo.server, place.repo.path))
    }
}

impl RepoView {
    /// Looks again at where the pull requests are, and reads them if something may have changed.
    pub(in crate::ui) fn follow_pulls(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let accounts = accounts::accounts(cx);
        let repo = main_remote(&snapshot.remotes).and_then(hosted);
        let place = repo.map(|repo| {
            let (service, account) = place_of(&repo, &accounts);
            (Place { service, repo }, account.cloned())
        });
        let (place, account) = place.unzip();
        let account = account.flatten();
        let branches = snapshot.remote_targets();
        let is_same = self.pulls.place == place && self.pulls.account == account;
        let has_moved = self.pulls.branches != branches;
        if !is_same {
            let card = self.pulls.card.take();
            self.pulls = Pulls {
                place,
                account,
                card,
                ..Pulls::default()
            };
        }
        self.pulls.branches = branches;
        if self.pulls.account.is_some() && (!is_same || has_moved) {
            self.read_pulls(false, cx);
        }
        if !is_same {
            self.refs_changed();
        }
        self.mark_pulls(cx);
    }

    /// The repository has just come on screen, or its window in front.
    pub(in crate::ui) fn wake_pulls(&mut self, cx: &mut Context<Self>) {
        let is_old = self.pulls.read_at.is_none_or(|at| at.elapsed() >= WATCH);
        if self.pulls.account.is_some() && is_old {
            self.read_pulls(false, cx);
        }
    }

    /// Reads the list, at once if the user asked for it.
    pub(super) fn read_pulls(&mut self, is_asked: bool, cx: &mut Context<Self>) {
        let Some(Place {
            service: Some(service),
            repo,
        }) = self.pulls.place.clone()
        else {
            return;
        };
        let since = self.pulls.read_at.map(|at| at.elapsed());
        let pause = since.map_or(Duration::ZERO, |since| PAUSE.saturating_sub(since));
        let used = self.pulls.forge.clone();
        self.pulls._watch = None;
        self.pulls._reading = Some(cx.spawn(async move |this, cx| {
            if !is_asked && !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let _ = this.update(cx, |view, _| view.pulls.read_at = Some(Instant::now()));
            let login = accounts::login(&home_of(service, &repo), cx).await;
            let read = match login {
                Some(Ok(login)) => {
                    let read = cx.background_spawn(async move {
                        let forge = match used {
                            Some((known, forge)) if known == login => forge,
                            _ => Arc::from(fluxio_forge::open(service, &repo, login.clone())?),
                        };
                        let pulls = forge.pull_requests()?;
                        Ok(((login, forge), pulls))
                    });
                    read.await
                }
                Some(Err(error)) => Err(error),
                None => Err(ForgeError::SignIn),
            };
            let _ = this.update(cx, |view, cx| {
                view.pulls._reading = None;
                match read {
                    Ok((forge, pulls)) => {
                        view.pulls.forge = Some(forge);
                        view.pulls.failure = None;
                        view.show_pulls(pulls, cx);
                    }
                    // What was read before stays.
                    Err(error) => view.pulls.failure = Some(error),
                }
                view.pulls_changed(cx);
                view.watch_pulls(cx);
            });
        }));
        self.pulls_changed(cx);
    }

    /// Reads the list again, as the user asks.
    pub fn reload_pulls(&mut self, cx: &mut Context<Self>) {
        self.read_pulls(true, cx);
    }

    fn show_pulls(&mut self, read: fluxio_core::PullRequests, cx: &mut Context<Self>) {
        let pulls = &mut self.pulls;
        pulls.is_known = true;
        pulls.has_more = read.has_more;
        pulls.shown = read.shown;
        if let Some(account) = &pulls.account {
            mine_first(&mut pulls.shown, &account.name);
        }
        // What has ended is known for good; the rest is asked for again.
        let shown = std::mem::take(&mut pulls.known);
        let stays = |(number, known): &(u64, Known)| {
            let pull = pulls.shown.iter().find(|pull| pull.number == *number);
            let same = pull.is_some_and(|pull| pull.source.commit == known.commit);
            same && matches!(known.state(), CheckState::Passed | CheckState::Failed)
        };
        pulls.known = shown.into_iter().filter(stays).collect();
        if pulls
            .selected
            .is_some_and(|number| pulls.get(number).is_none())
        {
            pulls.selected = None;
        }
        self.mark_pulls(cx);
        self.ask_selected_checks(cx);
    }

    /// Finds again which branches have a pull request.
    fn mark_pulls(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        self.pulls.marks = match self.pulls.shown.is_empty() {
            true => HashMap::new(),
            false => marks(
                &self.pulls.shown,
                &snapshot.remotes,
                &snapshot.refs,
                snapshot.branch_states(),
            ),
        };
        cx.notify();
    }

    pub(super) fn pulls_changed(&mut self, cx: &mut Context<Self>) {
        self.refs_changed();
        cx.notify();
    }

    /// Reads the list again after a while, as long as a check runs and the user is there.
    fn watch_pulls(&mut self, cx: &mut Context<Self>) {
        let pulls = &self.pulls;
        let runs = |pull| pulls.state(pull) == Some(CheckState::Running);
        if pulls._watch.is_some() || !pulls.shown.iter().any(runs) {
            return;
        }
        // A server that asks for some rest gets it.
        let wait = match &pulls.failure {
            Some(ForgeError::Busy(Some(wait))) => WATCH.max(*wait),
            _ => WATCH,
        };
        self.pulls._watch = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |view, cx| {
                view.pulls._watch = None;
                // Otherwise, the next look at the window reads it.
                if view.is_window_active() && !is_out_of_sight(cx.entity_id(), cx) {
                    view.reload_pulls(cx);
                }
            });
        }));
    }

    /// Asks for the checks of the pull requests on screen that the list said nothing of.
    pub(in crate::ui) fn ask_shown_checks(
        &mut self,
        rows: &[PanelRow],
        shown: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let rows = rows.get(shown).unwrap_or_default();
        let wanted: Vec<u64> = rows
            .iter()
            .filter_map(|row| match row {
                PanelRow::Pull(number) => self.pulls.get(*number),
                _ => None,
            })
            .filter(|pull| self.pulls.state(pull).is_none())
            .map(|pull| pull.number)
            .collect();
        // Only what is on screen now: the rows passed meanwhile have lost their turn.
        self.pulls.queue = wanted.into();
        let pulls = &self.pulls;
        let selected = pulls.selected.and_then(|number| pulls.get(number));
        if let Some(pull) = selected.filter(|pull| pulls.known(pull).is_none()) {
            let number = pull.number;
            self.pulls.queue.push_front(number);
        }
        self.ask_checks(cx);
    }

    fn ask_selected_checks(&mut self, cx: &mut Context<Self>) {
        let pulls = &mut self.pulls;
        let selected = pulls.selected.and_then(|number| pulls.get(number));
        if let Some(pull) = selected.filter(|pull| pulls.known(pull).is_none()) {
            let number = pull.number;
            pulls.queue.push_front(number);
            self.ask_checks(cx);
        }
    }

    fn ask_checks(&mut self, cx: &mut Context<Self>) {
        let Some((_, forge)) = self.pulls.forge.clone() else {
            return;
        };
        while self.pulls.asking.len() < AT_ONCE {
            let Some(number) = self.pulls.queue.pop_front() else {
                return;
            };
            let Some(pull) = self.pulls.get(number).cloned() else {
                continue;
            };
            if !self.pulls.asking.insert(number) {
                continue;
            }
            let (forge, commit) = (forge.clone(), pull.source.commit.clone());
            let asked = cx.background_spawn(async move { forge.checks(&pull) });
            cx.spawn(async move |this, cx| {
                let mut checks = asked.await;
                if let Ok(checks) = &mut checks {
                    checks.sort_by_key(|check| rank(check.state));
                }
                let _ = this.update(cx, |view, cx| {
                    view.pulls.asking.remove(&number);
                    view.pulls.known.insert(number, Known { commit, checks });
                    view.ask_checks(cx);
                    view.watch_pulls(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The rows of the section; nothing when the repository is on no server.
    pub(in crate::ui) fn pull_rows(&self, filter: &str, cx: &App) -> Vec<PanelRow> {
        let pulls = &self.pulls;
        let Some(place) = &pulls.place else {
            return Vec::new();
        };
        let kind = SectionKind::Pulls {
            merges: place.service == Some(Service::GitLab),
        };
        let collapsed = self.collapsed_sections.contains(&kind);
        let is_filtering = !filter.trim().is_empty();
        if pulls.account.is_none() {
            let hidden = Settings::load(&settings_dir(cx)).hidden_sign_ins;
            if is_filtering || hidden.contains(&place.repo.server) {
                return Vec::new();
            }
            return vec![PanelRow::PullNote(PullNote::SignIn)];
        }
        let found = pulls.shown.iter().filter(|pull| {
            !is_filtering || has_text(pull, &number_text_of(place, pull.number), filter)
        });
        let found: Vec<PanelRow> = found.map(|pull| PanelRow::Pull(pull.number)).collect();
        if is_filtering && found.is_empty() {
            return Vec::new();
        }
        let mut rows = vec![PanelRow::Section {
            kind,
            count: found.len(),
            collapsed,
        }];
        if collapsed {
            return rows;
        }
        let note = match (&pulls.failure, pulls.is_known) {
            (Some(_), _) => Some(PullNote::Failed),
            (None, false) => Some(PullNote::Reading),
            (None, true) if found.is_empty() => Some(PullNote::Nothing),
            _ => None,
        };
        rows.extend(note.map(PanelRow::PullNote));
        rows.extend(found);
        if pulls.has_more && !is_filtering {
            rows.push(PanelRow::PullNote(PullNote::More));
        }
        rows
    }

    /// The pull request of a branch, by full name.
    pub(in crate::ui) fn pull_mark(&self, branch: &str) -> Option<(&PullRequest, bool)> {
        let mark = self.pulls.marks.get(branch)?;
        Some((self.pulls.shown.get(mark.index)?, mark.is_behind))
    }

    pub fn selected_pull(&self) -> Option<&PullRequest> {
        self.pulls.get(self.pulls.selected?)
    }

    /// Shows a pull request on the right, and its last commit in the graph when it is there.
    pub fn select_pull(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.pulls.get(number).map(|pull| &pull.source.commit) else {
            return;
        };
        if let Some(row) = self.row_of_commit(commit) {
            self.focus_center(window, cx);
            self.select_row(row, cx);
        }
        self.make_room_for_pull(cx);
        self.pulls.selected = Some(number);
        self.ask_selected_checks(cx);
        cx.notify();
    }

    pub fn close_pull(&mut self, cx: &mut Context<Self>) {
        self.pulls.selected = None;
        cx.notify();
    }

    /// Opens the card that signs in to the service of this repository.
    pub(super) fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.pulls.place.clone() else {
            return;
        };
        let card = cx.new(|cx| match place.service {
            Some(service) => SignIn::to(service, place.repo, window, cx),
            None => SignIn::to_unknown(place.repo, window, cx),
        });
        let closed = cx.subscribe_in(&card, window, |view, _, _: &Closed, window, cx| {
            view.pulls.card = None;
            view.focus_center(window, cx);
            view.follow_pulls(cx);
        });
        self.pulls.card = Some((card, closed));
        cx.notify();
    }
}

fn number_text_of(place: &Place, number: u64) -> String {
    number_text(place.service.unwrap_or(Service::GitHub), number)
}
