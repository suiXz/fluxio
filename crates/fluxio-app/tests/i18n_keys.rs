use std::collections::BTreeSet;
use std::path::Path;

use fluxio_app::settings::Language;

const EN: &str = include_str!("../locales/en.yml");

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
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("locales")
            .join(format!("{}.yml", language.code()));
        let file = std::fs::read_to_string(&path).unwrap();
        let keys = key_set(&file);
        assert_eq!(
            en.symmetric_difference(&keys).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "{}",
            path.display()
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

#[test]
fn runtime_keys_exist() {
    let en = key_set(EN);
    for month in 1..=12 {
        assert!(en.contains(&format!("date.month.{month}")));
    }
    for appearance in fluxio_app::settings::Appearance::ALL {
        assert!(en.contains(&format!("settings.appearance.{}", appearance.code())));
    }
    for form in ["one", "other"] {
        assert!(en.contains(&format!("filter.hidden.{form}")));
    }
    for status in ["added", "modified", "deleted", "renamed"] {
        for form in ["one", "other"] {
            assert!(en.contains(&format!("detail.{status}.{form}")));
        }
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

#[test]
fn no_french_text_left_in_views() {
    let mut left = Vec::new();
    for (path, text) in sources("src/ui").into_iter().chain(sources("src/model")) {
        for line in text.lines() {
            if line.contains("KeyBinding::new(\"cmd-à\"") {
                continue;
            }
            for literal in literals(line) {
                let french = literal.chars().any(|c| "éèêàùçÉÀ…".contains(c));
                if french && literal != "…" {
                    left.push(format!("{}: {literal}", path.display()));
                }
            }
        }
    }
    assert_eq!(left, Vec::<String>::new());
}
