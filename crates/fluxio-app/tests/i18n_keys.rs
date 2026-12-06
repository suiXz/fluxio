use std::collections::BTreeSet;
use std::path::Path;

const EN: &str = include_str!("../locales/en.yml");
const FR: &str = include_str!("../locales/fr.yml");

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
fn both_languages_have_the_same_keys() {
    let en = key_set(EN);
    let fr = key_set(FR);
    assert!(!en.is_empty());
    assert_eq!(
        en.symmetric_difference(&fr).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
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
    for status in ["added", "modified", "deleted", "renamed"] {
        for form in ["one", "other"] {
            assert!(en.contains(&format!("detail.{status}.{form}")));
        }
    }
}
