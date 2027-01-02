use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use fluxio_app::settings::{Appearance, Language, SkinName};

const EN: &str = include_str!("../locales/en.yml");

fn file_of(language: Language) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(format!("{}.yml", language.code()));
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// Keys of a flat language file, in file order: one `key: "value"` per line.
fn keys(file: &str) -> Vec<String> {
    file.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(": ")?;
            let is_key = !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.');
            (is_key && value.starts_with('"')).then(|| key.to_string())
        })
        .collect()
}

fn key_set(file: &str) -> BTreeSet<String> {
    let all = keys(file);
    let set: BTreeSet<String> = all.iter().cloned().collect();
    assert_eq!(set.len(), all.len(), "duplicate key in a language file");
    set
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn sources(sub: &str) -> Vec<(std::path::PathBuf, String)> {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join(sub), &mut files);
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            (path, text)
        })
        .collect()
}

#[test]
fn every_language_has_the_same_keys() {
    let en = key_set(EN);
    assert!(!en.is_empty());
    for language in Language::ALL {
        let keys = key_set(&file_of(language));
        assert_eq!(
            en.symmetric_difference(&keys).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "{language:?}"
        );
    }
    for key in &en {
        let prefix = format!("{key}.");
        assert!(
            !en.iter().any(|other| other.starts_with(&prefix)),
            "{key} is the prefix of another key"
        );
    }
}

#[test]
fn every_key_used_in_code_exists() {
    let en = key_set(EN);
    for (path, text) in sources("src") {
        for (at, _) in text.match_indices("t!(\"") {
            // `print!("` also ends with `t!("`: the macro name must stand alone.
            let before = text[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = &text[at + 4..];
            let key = &rest[..rest.find('"').unwrap()];
            assert!(en.contains(key), "{}: unknown key {key}", path.display());
        }
    }
}

/// The keys made while the app runs: how the code writes them, and all they can be.
fn runtime_keys() -> BTreeMap<&'static str, Vec<String>> {
    let forms = |start: &str| ["one", "other"].map(|form| format!("{start}.{form}"));
    let statuses = ["added", "modified", "deleted", "renamed"];
    let starts = ["open", "clone", "create"];
    let of_hooks = |start: &str| {
        let names = fluxio_core::HOOK_NAMES.iter();
        let keys = names.map(|name| format!("{start}.{}", name.replace('-', "_")));
        keys.collect()
    };
    let modes = ["message", "content", "file"];
    BTreeMap::from([
        (
            "date.month.{month}",
            (1..=12)
                .map(|month| format!("date.month.{month}"))
                .collect(),
        ),
        (
            "detail.{name}.{form}",
            statuses
                .iter()
                .flat_map(|status| forms(&format!("detail.{status}")))
                .collect(),
        ),
        ("discard.done.{form}", forms("discard.done").into()),
        (
            "discard.too_large.{form}",
            forms("discard.too_large").into(),
        ),
        (
            "discard.done_lines.{form}",
            forms("discard.done_lines").into(),
        ),
        ("discard.goes.{form}", forms("discard.goes").into()),
        (
            "discard.lines_title.{form}",
            forms("discard.lines_title").into(),
        ),
        ("discard.returns.{form}", forms("discard.returns").into()),
        (
            "commit_graph.commits.{form}",
            forms("commit_graph.commits").into(),
        ),
        (
            "commit_graph.late.{form}",
            forms("commit_graph.late").into(),
        ),
        ("folders.changed.{}", forms("folders.changed").into()),
        ("folders.held.{}", forms("folders.held").into()),
        ("hook.effect.{name}", of_hooks("hook.effect")),
        ("hook.offer.title.{form}", forms("hook.offer.title").into()),
        ("hook.moment.{name}", of_hooks("hook.moment")),
        (
            "hook.window.count.{form}",
            forms("hook.window.count").into(),
        ),
        ("filter.hidden.{form}", forms("filter.hidden").into()),
        ("focus.folded.{form}", forms("focus.folded").into()),
        ("focus.since.{form}", forms("focus.since").into()),
        ("diff.unfold.{form}", forms("diff.unfold").into()),
        ("lines.selected.{form}", forms("lines.selected").into()),
        ("search.found.{form}", forms("search.found").into()),
        (
            "search.mode.{name}",
            modes.map(|mode| format!("search.mode.{mode}")).into(),
        ),
        (
            "search.mode.{name}_help",
            modes.map(|mode| format!("search.mode.{mode}_help")).into(),
        ),
        (
            "search.{start}.{form}",
            [forms("search.hidden"), forms("search.only_hidden")].concat(),
        ),
        (
            "settings.appearance.{}",
            Appearance::ALL
                .map(|appearance| format!("settings.appearance.{}", appearance.code()))
                .into(),
        ),
        (
            "settings.theme.{}",
            SkinName::ALL
                .map(|theme| format!("settings.theme.{}", theme.code()))
                .into(),
        ),
        (
            "setup.{name}.text",
            starts.map(|start| format!("setup.{start}.text")).into(),
        ),
        (
            "setup.{name}.title",
            starts.map(|start| format!("setup.{start}.title")).into(),
        ),
        ("stash.files.done.{form}", forms("stash.files.done").into()),
        (
            "stash.files.done_named.{form}",
            forms("stash.files.done_named").into(),
        ),
        ("working.files.{form}", forms("working.files").into()),
    ])
}

/// A literal with its holes filled: `date.month.{month}` gives `date.month.x`.
fn filled(literal: &str) -> String {
    let texts: Vec<&str> = literal.split(['{', '}']).step_by(2).collect();
    texts.join("x")
}

#[test]
fn every_key_made_while_running_exists() {
    let mut written = BTreeSet::new();
    for (_, text) in sources("src") {
        let literals = text.lines().flat_map(literals);
        // A file name may start with a hole, never a key.
        let made = |l: &String| l.find('{').is_some_and(|hole| hole > 0);
        written.extend(literals.filter(|l| made(l) && looks_like_a_key(&filled(l))));
    }
    let (en, keys) = (key_set(EN), runtime_keys());
    let listed: BTreeSet<String> = keys.keys().map(|key| key.to_string()).collect();
    assert_eq!(written, listed, "`runtime_keys` must tell all they can be");
    for key in keys.values().flatten() {
        assert!(en.contains(key), "{key} has no text");
    }
}

/// String literals of a line, comments left out.
fn literals(line: &str) -> Vec<String> {
    let (mut found, mut current, mut inside, mut escaped) =
        (Vec::new(), String::new(), false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if !inside {
            if c == '/' && chars.peek() == Some(&'/') {
                break;
            }
            inside = c == '"';
        } else if escaped {
            current.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            found.push(std::mem::take(&mut current));
            inside = false;
        } else {
            current.push(c);
        }
    }
    found
}

/// Names written like keys in the code: files, and Fluxio itself for the desktops of Linux.
const NAMES: [&str; 8] = [
    "cargo.lock",
    "cmakelists.txt",
    "composer.lock",
    "io.github.suixz.fluxio",
    "licenses.txt",
    "package.json",
    "settings.backup.json",
    "settings.json",
];

/// How the programs of Windows and the files of projects end: their names are written like keys too.
const ENDINGS: [&str; 7] = [".bat", ".exe", ".lock", ".mod", ".sum", ".toml", ".txt"];

fn is_a_name(literal: &str) -> bool {
    NAMES.contains(&literal) || ENDINGS.iter().any(|end| literal.ends_with(end))
}

/// Whether `key` fits `pattern`, where a `{…}` segment stands for any segment.
fn fits(key: &str, pattern: &str) -> bool {
    let (key, pattern): (Vec<_>, Vec<_>) = (key.split('.').collect(), pattern.split('.').collect());
    key.len() == pattern.len()
        && key
            .iter()
            .zip(pattern)
            .all(|(part, wanted)| wanted.starts_with('{') || *part == wanted)
}

/// Whether a literal is written like a key, such as `date.day` or `date.month.{month}`.
fn looks_like_a_key(literal: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    let mut parts = literal.split('.');
    parts.next().is_some_and(word)
        && literal.contains('.')
        && parts.all(|part| word(part) || (part.starts_with('{') && part.ends_with('}')))
}

#[test]
fn every_literal_written_like_a_key_exists() {
    let en = key_set(EN);
    let (mut checked, mut unknown) = (BTreeSet::new(), Vec::new());
    for (path, text) in sources("src") {
        for literal in text.lines().flat_map(literals) {
            if !looks_like_a_key(&literal) || is_a_name(&literal) {
                continue;
            }
            if !en.iter().any(|key| fits(key, &literal)) {
                unknown.push(format!("{}: {literal}", path.display()));
            }
            checked.insert(literal);
        }
    }
    assert_eq!(unknown, Vec::<String>::new());
    // Passed through a field, a function and a format.
    for key in ["columns.author", "date.day", "date.month.{month}"] {
        assert!(checked.contains(key), "{key} is not checked");
    }
}

#[test]
fn no_french_text_left_in_views() {
    let mut left = Vec::new();
    for (path, text) in sources("src/ui").into_iter().chain(sources("src/model")) {
        for line in text.lines() {
            for literal in literals(line) {
                let french = literal.chars().any(|c| "éèêàùçÉÀ…".contains(c));
                // Shortcuts name the keys of an AZERTY keyboard; a theme keeps its French name.
                let kept =
                    literal == "…" || literal == "Récif" || literal.starts_with("secondary-");
                if french && !kept {
                    left.push(format!("{}: {literal}", path.display()));
                }
            }
        }
    }
    assert_eq!(left, Vec::<String>::new());
}

/// Texts written as in English in another language; a new language has to give its own list.
fn same_as_english(language: Language) -> &'static [&'static str] {
    match language {
        Language::En => &[],
        Language::Fr => &SAME_IN_FRENCH,
    }
}

/// Texts written the same in French: git's own words, and a few that both languages share.
const SAME_IN_FRENCH: [&str; 108] = [
    "about.version",
    "auto_fetch.ago",
    "auto_fetch.hour",
    "auto_fetch.minutes",
    "blame.open",
    "columns.date",
    "columns.menu.date",
    "columns.menu.sha",
    "columns.sha",
    "commit.amend.button",
    "commit.amend.menu",
    "commit.button",
    "commit_graph.commits.one",
    "commit_graph.commits.other",
    "commit_graph.ready.text",
    "commit_graph.title",
    "conflict.patch",
    "date.month_year",
    "detail.commit",
    "discard.confirm",
    "discard.some.button",
    "edit.diff",
    "fetch.button",
    "file_menu.blame",
    "flow.example.feature",
    "flow.example.hotfix",
    "flow.example.release",
    "flow.finish.version",
    "flow.group.feature",
    "flow.group.release",
    "flow.name.tag",
    "history.count.one",
    "history.count.other",
    "hook.window.count.one",
    "hook.window.count.other",
    "image.about",
    "image.as_image",
    "journal.auto",
    "journal.title",
    "label.tag",
    "lfs.patterns.menu",
    "merge.confirm",
    "operation.abort",
    "operation.series.cherry_pick",
    "operation.series.revert",
    "palette.action_placeholder",
    "palette.actions",
    "palette.branches",
    "palette.key.actions",
    "palette.key.checkout",
    "palette.key.diff",
    "palette.ref.tag",
    "pick.revert_merge.confirm",
    "pick.stash",
    "pull.button",
    "pull.merge_now",
    "pull.mode.rebase",
    "pull.rebase_now",
    "push.button",
    "push.force.button",
    "push.force.menu",
    "push.force.offer",
    "push.to.remote",
    "rebase.base",
    "rebase.count",
    "rebase.onto_confirm",
    "rebase.reword_menu",
    "reflog.commits.one",
    "reflog.commits.other",
    "reflog.picks_group",
    "reflog.title",
    "refs.section.flow",
    "refs.section.local",
    "refs.section.remote",
    "refs.section.stashes",
    "refs.section.submodules",
    "refs.section.tags",
    "refs.section.worktrees",
    "refs_menu.switch",
    "search.mode.message",
    "settings.apps.group",
    "settings.apps.terminal",
    "settings.git.group",
    "settings.lfs.label",
    "shortcuts.group.files",
    "shortcuts.group.terminal",
    "shortcuts.join",
    "shortcuts.keep",
    "stage.file",
    "stage.some",
    "stash.apply.menu",
    "stash.drop.confirm",
    "stash.drop.menu",
    "stash.files.confirm",
    "stash.files.menu",
    "stash.pop.menu",
    "stash.push.confirm",
    "tag.checkout.confirm",
    "template.title",
    "terminal.menu",
    "time.milliseconds",
    "time.minutes",
    "time.seconds",
    "unstage.file",
    "unstage.some",
    "upstream.menu",
    "working.staged",
    "working.unstaged",
];

#[test]
fn every_text_is_translated() {
    let values = |file: &str| -> BTreeMap<String, String> {
        let lines = file.lines().filter_map(|line| line.split_once(": "));
        lines
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    };
    let en = values(EN);
    for language in Language::ALL {
        if language == Language::En {
            continue;
        }
        let other = values(&file_of(language));
        let same: Vec<&str> = en
            .iter()
            .filter(|(key, value)| other.get(*key) == Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        assert_eq!(same, same_as_english(language), "{language:?}");
    }
}

/// What git names is not translated: a name is then the same in Fluxio, in a terminal and in a guide.
#[test]
fn french_keeps_the_names_of_git() {
    let french = file_of(Language::Fr).to_lowercase();
    let translated = [
        "indexer",
        "indexé",
        "sous-module",
        "pousser",
        "poussé",
        "gitflow",
    ];
    let wrong: Vec<&str> = french
        .lines()
        .filter(|line| !line.starts_with("palette.also."))
        .filter(|line| translated.iter().any(|word| line.contains(word)))
        .collect();
    assert_eq!(wrong, Vec::<&str>::new());
}
