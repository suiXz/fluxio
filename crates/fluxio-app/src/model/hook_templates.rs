//! Scripts to start a hook from, written for the project they are for.

use std::path::Path;

use rust_i18n::t;

/// What a new hook can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    /// Runs a command that checks the project.
    Command,
    /// Refuses commits on some branches.
    Protect,
    /// Refuses a title that is not `type: subject`.
    Title,
    /// Adds the ticket named by the branch to the message.
    Ticket,
    Tests,
    /// Installs the packages again when their list has changed.
    Packages,
    Empty,
}

impl Template {
    /// Those that make sense at a moment, given by the name of its hook.
    pub fn of(hook: &str) -> &'static [Template] {
        match hook {
            "pre-commit" => &[Template::Command, Template::Protect, Template::Empty],
            "commit-msg" => &[Template::Title, Template::Ticket, Template::Empty],
            "pre-push" => &[Template::Tests, Template::Empty],
            "post-checkout" | "post-merge" => &[Template::Packages, Template::Empty],
            _ => &[Template::Empty],
        }
    }

    pub fn name(self) -> String {
        match self {
            Template::Command => t!("hook.template.command"),
            Template::Protect => t!("hook.template.protect"),
            Template::Title => t!("hook.template.title"),
            Template::Ticket => t!("hook.template.ticket"),
            Template::Tests => t!("hook.template.tests"),
            Template::Packages => t!("hook.template.packages"),
            Template::Empty => t!("hook.template.empty"),
        }
        .into_owned()
    }

    pub fn script(self, hook: &str, project: &Project) -> String {
        let body = match self {
            Template::Command => {
                format!(
                    "# {}\n{} || exit 1\n",
                    t!("hook.script.command"),
                    project.check
                )
            }
            Template::Protect => PROTECT
                .replace("WHAT", &t!("hook.script.protect"))
                .replace("REFUSAL", &t!("hook.script.protected")),
            Template::Title => TITLE
                .replace("WHAT", &t!("hook.script.title"))
                .replace("REFUSAL", &t!("hook.script.bad_title")),
            Template::Ticket => TICKET
                .replace("WHAT", &t!("hook.script.ticket"))
                .replace("EXAMPLE", &t!("hook.script.ticket_example")),
            // What git gives to the hook is for the lines that follow.
            Template::Tests => format!(
                "# {}\n{} </dev/null || exit 1\n",
                t!("hook.script.tests"),
                project.test
            ),
            Template::Packages => PACKAGES
                .replace("WHAT", &t!("hook.script.packages"))
                .replace("LIST", &project.list)
                .replace("INSTALL", &project.install)
                .replace(
                    "BETWEEN",
                    match hook {
                        "post-merge" => "ORIG_HEAD HEAD",
                        _ => r#""$1" "$2""#,
                    },
                ),
            Template::Empty => String::new(),
        };
        format!("#!/bin/sh\n{body}")
    }
}

const PROTECT: &str = r#"# WHAT
protected="main master"

branch=$(git symbolic-ref --short -q HEAD)
for name in $protected; do
  if [ "$branch" = "$name" ]; then
    echo "REFUSAL"
    exit 1
  fi
done
"#;

const TITLE: &str = r#"# WHAT
types="feat|fix|docs|refactor|test|chore|perf|build|ci"

title=$(head -n 1 "$1")
if ! printf '%s' "$title" |
  grep -qE "^((Merge|Revert|fixup!|squash!) |($types)(\([^)]+\))?!?: .)"; then
  echo "REFUSAL"
  exit 1
fi
"#;

const TICKET: &str = r#"# WHAT
# EXAMPLE
ticket=$(git symbolic-ref --short -q HEAD | grep -oE '[A-Z]+-[0-9]+' | head -n 1)

if [ -n "$ticket" ] && grep -q '^[^#]' "$1"; then
  git interpret-trailers --in-place --if-exists addIfDifferent \
    --trailer "Refs: $ticket" "$1"
fi
"#;

const PACKAGES: &str = r#"# WHAT
list="LIST"

if git diff --name-only BETWEEN | grep -qxF "$list"; then
  INSTALL
fi
"#;

/// The commands of a project, from the files at its root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub check: String,
    pub test: String,
    /// The file that lists its packages.
    pub list: String,
    pub install: String,
}

/// Lists of packages, with the command that installs them.
const LISTS: [(&str, &str); 9] = [
    ("package-lock.json", "npm install"),
    ("yarn.lock", "yarn install"),
    ("pnpm-lock.yaml", "pnpm install"),
    ("bun.lock", "bun install"),
    ("composer.lock", "composer install"),
    ("Gemfile.lock", "bundle install"),
    ("requirements.txt", "pip install -r requirements.txt"),
    ("go.sum", "go mod download"),
    ("Cargo.lock", "cargo fetch"),
];

impl Project {
    pub fn read(root: &Path) -> Self {
        let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
        let has = |name: &str| root.join(name).is_file();
        let (list, install) = LISTS
            .into_iter()
            .find(|(list, _)| has(list))
            .unwrap_or(LISTS[0]);
        let runner = install.split(' ').next().unwrap_or_default();
        let runner = match runner {
            "yarn" | "pnpm" | "bun" => runner,
            _ => "npm",
        };
        let package = read("package.json").unwrap_or_default();
        let package: serde_json::Value = serde_json::from_str(&package).unwrap_or_default();
        let of_package = |script: &str| {
            let is_there = package["scripts"][script].is_string();
            is_there.then(|| format!("{runner} run {script}"))
        };
        let makefile = read("Makefile").unwrap_or_default();
        let of_make = |target: &str| {
            let start = format!("{target}:");
            let is_there = makefile.lines().any(|line| line.starts_with(&start));
            is_there.then(|| format!("make {target}"))
        };
        let python = read("pyproject.toml").unwrap_or_default();
        let known = |file: &str, command: &str| has(file).then(|| command.to_owned());
        let ruff = || python.contains("ruff").then(|| "ruff check .".to_owned());
        let pytest = || python.contains("pytest").then(|| "pytest".to_owned());
        let check = known("Cargo.toml", "cargo fmt --check")
            .or_else(|| of_package("lint"))
            .or_else(|| known("go.mod", "go vet ./..."))
            .or_else(ruff)
            .or_else(|| of_make("lint"))
            .or_else(|| of_make("check"));
        let test = known("Cargo.toml", "cargo test")
            .or_else(|| of_package("test"))
            .or_else(|| known("go.mod", "go test ./..."))
            .or_else(pytest)
            .or_else(|| of_make("test"));
        Self {
            // Spaces left at the end of lines are a mistake in any project.
            check: check.unwrap_or_else(|| "git diff --cached --check".into()),
            test: test.unwrap_or_else(|| "make test".into()),
            list: list.into(),
            install: install.into(),
        }
    }
}
