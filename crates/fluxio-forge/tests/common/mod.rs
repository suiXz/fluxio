//! The same three pull requests, which every service tells in its own words.

use fluxio_core::{CheckState, Forge, HostedRepo, PullRequest, PullSource, Service};
use fluxio_forge::Login;
use fluxio_testkit::ApiServer;

pub const TOKEN: &str = "secret";

/// The repository `path` of the service that `server` stands for.
pub fn open(server: &ApiServer, service: Service, path: &str) -> Box<dyn Forge> {
    let repo = HostedRepo {
        server: server.address(),
        path: path.into(),
    };
    fluxio_forge::open(service, &repo, Login::Token(TOKEN.into())).expect("a client")
}

/// A ready one, a draft from a fork, and one whose fork is deleted.
pub fn three(
    own: &str,
    fork: &str,
    checks: [Option<CheckState>; 3],
    page: impl Fn(u64) -> String,
) -> Vec<PullRequest> {
    let pull =
        |number, title: &str, author: &str, repo: Option<&str>, branch: &str, commit| PullRequest {
            number,
            title: title.into(),
            author: author.into(),
            is_draft: number == 41,
            source: PullSource {
                repo: repo.map(str::to_owned),
                branch: branch.into(),
                commit: String::from(commit),
            },
            target: "main".into(),
            checks: checks[(42 - number) as usize],
            page: page(number),
        };
    vec![
        pull(
            42,
            "Export as CSV",
            "bruno",
            Some(own),
            "feature/export",
            "4242424242424242424242424242424242424242",
        ),
        pull(
            41,
            "Sort \"reports\"",
            "chloe",
            Some(fork),
            "main",
            "4141414141414141414141414141414141414141",
        ),
        pull(
            40,
            "Éviter l’arrêt",
            "alice",
            None,
            "gone",
            "4040404040404040404040404040404040404040",
        ),
    ]
}

/// The name and the state of each check of the first one.
pub fn checks_of_first(forge: &dyn Forge, pulls: &[PullRequest]) -> Vec<(String, CheckState)> {
    let checks = forge.checks(&pulls[0]).expect("the checks");
    checks.into_iter().map(|c| (c.name, c.state)).collect()
}

pub fn named(checks: &[(&str, CheckState)]) -> Vec<(String, CheckState)> {
    checks.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect()
}
