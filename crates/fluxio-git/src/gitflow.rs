//! GitFlow in a repository: its settings, as the git-flow tools read them, and its two branches.

use std::sync::atomic::AtomicBool;

use fluxio_core::{FlowKind, GitFlow};
use gix::bstr::ByteSlice;

use crate::actions::{Git, GitFailure, GitProblem, is_branch_name};

/// The settings of GitFlow; nothing until a tool or Fluxio has prepared the repository.
pub(crate) fn settings(repo: &gix::Repository) -> Option<GitFlow> {
    let config = repo.config_snapshot();
    // git-flow-next only reads its own settings once it has written them.
    if config.string("gitflow.version").is_some() {
        return of_git_flow_next(&config);
    }
    let value = |key: &str| Some(config.string(key)?.to_str_lossy().into_owned());
    let branch = |key: &str| value(key).filter(|name| !name.is_empty());
    let names = GitFlow::default();
    Some(GitFlow {
        main: branch("gitflow.branch.master")?,
        develop: branch("gitflow.branch.develop")?,
        feature: value("gitflow.prefix.feature").unwrap_or(names.feature),
        release: value("gitflow.prefix.release").unwrap_or(names.release),
        hotfix: value("gitflow.prefix.hotfix").unwrap_or(names.hotfix),
        tag: value("gitflow.prefix.versiontag").unwrap_or_default(),
        is_foreign: false,
    })
}

/// The settings of git-flow-next, which has a section for each branch and each kind.
fn of_git_flow_next(config: &gix::config::Snapshot<'_>) -> Option<GitFlow> {
    let value = |branch: &str, key: &str| {
        let value = config.string(&format!("gitflow.branch.{branch}.{key}"))?;
        Some(value.to_str_lossy().into_owned())
    };
    let sections = config.plumbing().sections_by_name("gitflow")?;
    let branches = sections.filter_map(|section| {
        let name = section.header().subsection_name()?.to_str().ok()?;
        name.strip_prefix("branch.").map(str::to_owned)
    });
    let bases = branches.filter(|name| value(name, "type").as_deref() == Some("base"));
    let bases: Vec<(String, Option<String>)> = bases
        .map(|name| {
            let parent = value(&name, "parent").filter(|parent| !parent.is_empty());
            (name, parent)
        })
        .collect();
    let (main, _) = bases.iter().find(|(_, parent)| parent.is_none())?;
    let on_main = |parent: &Option<String>| parent.as_ref() == Some(main);
    let (develop, _) = bases.iter().find(|(_, parent)| on_main(parent))?;
    let prefix = |kind: &str| value(kind, "prefix").unwrap_or_default();
    Some(GitFlow {
        main: main.clone(),
        develop: develop.clone(),
        feature: prefix("feature"),
        release: prefix("release"),
        hotfix: prefix("hotfix"),
        tag: value("release", "tagprefix").unwrap_or_default(),
        is_foreign: true,
    })
}

/// Whether branches can start with this.
pub fn is_prefix(prefix: &str) -> bool {
    is_branch_name(&format!("{prefix}x"))
}

impl Git {
    /// Makes the branches that are missing here, then writes the settings that git-flow reads too.
    pub(crate) fn prepare_flow(
        &self,
        flow: &GitFlow,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let prefixes = FlowKind::ALL.map(|kind| flow.prefix(kind));
        let mut prefixes = prefixes.into_iter().chain([flow.tag.as_str()]);
        if let Some(wrong) = prefixes.find(|prefix| !is_prefix(prefix)) {
            return Err(GitProblem::InvalidName(wrong.to_owned()).into());
        }
        let run = |args: &[&str]| self.launch(self.command().args(args), None, cancelled);
        for name in [&flow.main, &flow.develop] {
            if self.has_branch(name) {
                continue;
            }
            if let Some(there) = self.branch_of_a_remote(name) {
                run(&["branch", "--track", name, &there])?;
            } else if name == &flow.develop {
                let main = format!("refs/heads/{}", flow.main);
                run(&["branch", "--no-track", name, &main])?;
            } else {
                return Err(GitProblem::NoBranch(name.clone()).into());
            }
        }
        for (key, value) in [
            ("branch.master", &flow.main),
            ("branch.develop", &flow.develop),
            ("prefix.feature", &flow.feature),
            ("prefix.release", &flow.release),
            ("prefix.hotfix", &flow.hotfix),
            ("prefix.versiontag", &flow.tag),
        ] {
            let key = format!("gitflow.{key}");
            run(&["config", "--local", "--replace-all", &key, value])?;
        }
        Ok(())
    }

    pub(crate) fn has_branch(&self, name: &str) -> bool {
        let name = format!("refs/heads/{name}");
        self.read(&["show-ref", "--verify", "--quiet", &name])
            .is_some()
    }

    /// The branch of this name on a remote, as last seen here: the one of `origin` first.
    fn branch_of_a_remote(&self, name: &str) -> Option<String> {
        let remotes = self.read(&["remote"])?;
        let mut remotes: Vec<&str> = remotes.lines().collect();
        remotes.sort_by_key(|remote| *remote != "origin");
        let mut there = remotes
            .into_iter()
            .map(|remote| format!("refs/remotes/{remote}/{name}"));
        there.find(|full| {
            self.read(&["show-ref", "--verify", "--quiet", full])
                .is_some()
        })
    }
}
