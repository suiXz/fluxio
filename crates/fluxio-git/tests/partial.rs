mod common;

use std::path::Path;

use common::git;
use fluxio_core::{ChangeArea, DiffLine, LineKind, ReadError, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::programs::TerminalEnv;

const FILE: &str = "file.txt";

struct Repo {
    dir: tempfile::TempDir,
}

/// A repository where `file` holds `committed`, then `on_disk`.
fn repo(file: &str, committed: Option<&str>, on_disk: &str) -> Repo {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.path().join("other"), "x\n").unwrap();
    if let Some(committed) = committed {
        std::fs::write(dir.path().join(file), committed).unwrap();
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);
    std::fs::write(dir.path().join(file), on_disk).unwrap();
    Repo { dir }
}

impl Repo {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn reader(&self) -> GixRepository {
        GixRepository::open(self.root()).unwrap()
    }

    /// Changed lines of a file, as `+text` or `-text`, with what the diff shows.
    fn lines(&self, area: ChangeArea, file: &str) -> Vec<(String, DiffLine)> {
        let diff = self.reader().working_file_diff(area, file).unwrap();
        let lines = diff.hunks.into_iter().flat_map(|hunk| hunk.lines);
        lines
            .filter_map(|line| {
                let sign = match line.kind {
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                    LineKind::Context => return None,
                };
                Some((format!("{sign}{}", line.content), line))
            })
            .collect()
    }

    /// Moves the lines named by `wanted` out of `area`.
    fn take(&self, area: ChangeArea, file: &str, wanted: &[&str]) -> Result<(), ReadError> {
        let lines = self.lines(area, file).into_iter();
        let selected: Vec<DiffLine> = lines
            .filter(|(name, _)| wanted.contains(&name.as_str()))
            .map(|(_, line)| line)
            .collect();
        assert!(selected.len() >= wanted.len(), "{wanted:?} not in the diff");
        let patch = self.reader().partial_patch(area, file, &selected)?;
        let reverse = area == ChangeArea::Staged;
        let action = GitAction::Patch {
            patch: patch.expect("a part of the change"),
            reverse,
        };
        let user = Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.root().to_path_buf(),
        };
        user.run(&action).unwrap();
        Ok(())
    }

    fn index(&self, file: &str) -> Vec<u8> {
        let output = std::process::Command::new("git")
            .current_dir(self.root())
            .args(["cat-file", "blob", &format!(":{file}")])
            .output()
            .unwrap();
        assert!(output.status.success());
        output.stdout
    }

    fn index_text(&self, file: &str) -> String {
        String::from_utf8(self.index(file)).unwrap()
    }
}

use ChangeArea::{Staged, Unstaged};

#[test]
fn only_the_selected_lines_are_staged() {
    let repo = repo(FILE, Some("1\n2\n3\n"), "1\ntwo\n3\nfour\n");
    repo.take(Unstaged, FILE, &["+four"]).unwrap();
    assert_eq!(repo.index_text(FILE), "1\n2\n3\nfour\n");
    repo.take(Unstaged, FILE, &["-2"]).unwrap();
    assert_eq!(repo.index_text(FILE), "1\n3\nfour\n");
    let disk = std::fs::read_to_string(repo.root().join(FILE)).unwrap();
    assert_eq!(disk, "1\ntwo\n3\nfour\n");
}

#[test]
fn only_the_selected_lines_are_unstaged() {
    let repo = repo(FILE, Some("1\n2\n3\n"), "1\ntwo\n3\nfour\n");
    git(repo.root(), &["add", FILE]);
    repo.take(Staged, FILE, &["-2", "+two"]).unwrap();
    assert_eq!(repo.index_text(FILE), "1\n2\n3\nfour\n");
    let disk = std::fs::read_to_string(repo.root().join(FILE)).unwrap();
    assert_eq!(disk, "1\ntwo\n3\nfour\n");
}

#[test]
fn hunks_far_apart_are_taken_one_by_one() {
    let before: String = (1..=60).map(|i| format!("{i}\n")).collect();
    let after = before
        .replace("\n5\n", "\n5\na\nb\n")
        .replace("\n30\n", "\nthirty\n")
        .replace("\n55\n", "\n");
    let repo = repo(FILE, Some(&before), &after);
    repo.take(Unstaged, FILE, &["-30", "+thirty", "-55"])
        .unwrap();
    let expected = before
        .replace("\n30\n", "\nthirty\n")
        .replace("\n55\n", "\n");
    assert_eq!(repo.index_text(FILE), expected);
    git(repo.root(), &["add", FILE]);
    repo.take(Staged, FILE, &["+b", "-55"]).unwrap();
    let expected = before
        .replace("\n5\n", "\n5\na\n")
        .replace("\n30\n", "\nthirty\n");
    assert_eq!(repo.index_text(FILE), expected);
}

#[test]
fn a_part_of_a_long_file_is_staged_then_unstaged() {
    let before: String = (0..12_000).map(|i| format!("{i}\n")).collect();
    let after = before.replace("7\n", "seven\n");
    let repo = repo(FILE, Some(&before), &after);
    let part = ["-5007", "+500seven", "-11997", "+1199seven"];
    repo.take(Unstaged, FILE, &part).unwrap();
    let expected = before
        .replace("\n5007\n", "\n500seven\n")
        .replace("\n11997\n", "\n1199seven\n");
    assert_eq!(repo.index_text(FILE), expected);
    repo.take(Staged, FILE, &part[..2]).unwrap();
    let expected = before.replace("\n11997\n", "\n1199seven\n");
    assert_eq!(repo.index_text(FILE), expected);
}

#[test]
fn part_of_a_new_file_is_staged() {
    let repo = repo("new file.txt", None, "1\n2\n3\n");
    repo.take(Unstaged, "new file.txt", &["+2"]).unwrap();
    assert_eq!(repo.index_text("new file.txt"), "2\n");
    git(repo.root(), &["add", "-A"]);
    repo.take(Staged, "new file.txt", &["+1", "+3"]).unwrap();
    assert_eq!(repo.index_text("new file.txt"), "2\n");
}

#[test]
fn part_of_a_deletion_is_staged() {
    let repo = repo(FILE, Some("1\n2\n3\n"), "");
    std::fs::remove_file(repo.root().join(FILE)).unwrap();
    repo.take(Unstaged, FILE, &["-2"]).unwrap();
    assert_eq!(repo.index_text(FILE), "1\n3\n");
}

#[test]
fn any_file_name_is_understood() {
    // Windows refuses some characters in a file name.
    let odd = ["a\"b\\c", "tab\there"]
        .into_iter()
        .filter(|_| !cfg!(windows));
    for name in ["two words", "é", "--cached"].into_iter().chain(odd) {
        let repo = repo(name, Some("1\n2\n"), "one\n2\nthree\n");
        repo.take(Unstaged, name, &["+three"]).unwrap();
        assert_eq!(repo.index_text(name), "1\n2\nthree\n", "{name:?}");
    }
}

#[test]
fn line_endings_and_spaces_are_kept() {
    let repo = repo(FILE, Some("1\r\n2\r\n3\r\n"), "1\r\n2  \t\r\n3\r\n4 \r\n");
    git(repo.root(), &["config", "apply.whitespace", "fix"]);
    repo.take(Unstaged, FILE, &["+4 "]).unwrap();
    assert_eq!(repo.index(FILE), b"1\r\n2\r\n3\r\n4 \r\n");
}

#[test]
fn a_last_line_without_newline_never_ends_up_in_the_middle() {
    let repo = repo(FILE, Some("1\n2"), "1\n2\n3");
    // `2` loses its newline in one version only: adding `3` alone would give `23`.
    let error = repo.take(Unstaged, FILE, &["+3"]).unwrap_err();
    assert!(matches!(error, ReadError::NotSplittable(_)), "{error}");
    assert_eq!(repo.index_text(FILE), "1\n2");
    repo.take(Unstaged, FILE, &["-2", "+2"]).unwrap();
    assert_eq!(repo.index_text(FILE), "1\n2\n");
}

#[test]
fn every_changed_line_is_the_whole_file() {
    let repo = repo(FILE, Some("1\n2\n"), "one\n2\n");
    let lines = repo.lines(Unstaged, FILE).into_iter();
    let all: Vec<DiffLine> = lines.map(|(_, line)| line).collect();
    let patch = repo.reader().partial_patch(Unstaged, FILE, &all).unwrap();
    assert_eq!(patch, None);
}

#[test]
fn a_file_changed_since_it_was_shown_is_refused() {
    let repo = repo(FILE, Some("1\n2\n3\n"), "1\ntwo\n3\nfour\n");
    let lines = repo.lines(Unstaged, FILE);
    let four = lines
        .into_iter()
        .find(|(name, _)| name == "+four")
        .unwrap()
        .1;
    std::fs::write(repo.root().join(FILE), "0\n1\ntwo\n3\nfour\n").unwrap();
    let result = repo.reader().partial_patch(Unstaged, FILE, &[four]);
    assert!(matches!(result, Err(ReadError::FileChanged(_))));
}

#[test]
fn what_is_not_plain_text_is_only_taken_as_a_whole() {
    let repo = repo(FILE, Some("1\n2\n"), "");
    std::fs::write(repo.root().join(FILE), b"caf\xe9\n2\n3\n").unwrap();
    let lines = repo.lines(Unstaged, FILE);
    let three = lines.into_iter().find(|(name, _)| name == "+3").unwrap().1;
    let result = repo.reader().partial_patch(Unstaged, FILE, &[three]);
    assert!(matches!(result, Err(ReadError::NotSplittable(_))));
}

/// Stages then unstages random parts of random edits, and compares with the same edit made by hand.
#[test]
fn random_parts_give_what_they_should() {
    let mut seed = 42u64;
    let mut random = move |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for round in 0..40 {
        let before: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
        let mut after = before.clone();
        for edit in 0..6 {
            let at = random(after.len());
            match random(3) {
                0 => after[at] = format!("changed {edit}"),
                1 => after.insert(at, format!("new {edit}")),
                _ => drop(after.remove(at)),
            }
        }
        let text = |lines: &[String]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        let repo = repo(FILE, Some(&text(&before)), &text(&after));
        for area in [Unstaged, Staged] {
            if area == Staged {
                git(repo.root(), &["add", FILE]);
            }
            let lines = repo.lines(area, FILE);
            let picked: Vec<bool> = lines.iter().map(|_| random(2) == 0).collect();
            let selected: Vec<DiffLine> = lines
                .iter()
                .zip(&picked)
                .filter(|(_, picked)| **picked)
                .map(|((_, line), _)| line.clone())
                .collect();
            if selected.is_empty() || selected.len() == lines.len() {
                continue;
            }
            // Walks the diff: each changed line is there if it was picked, or not, as it should.
            let diff = repo.reader().working_file_diff(area, FILE).unwrap();
            let (mut expected, mut next, mut old) = (Vec::new(), 0, 0usize);
            for line in diff.hunks.iter().flat_map(|h| &h.lines) {
                if let Some(number) = line.old_line {
                    expected.extend(before[old..number as usize - 1].iter().cloned());
                    old = number as usize;
                }
                let keep = match line.kind {
                    LineKind::Context => true,
                    kind => {
                        let picked = picked[next];
                        next += 1;
                        // In the index: added lines that are staged, removed ones that are not.
                        let staged = picked == (area == Unstaged);
                        staged == (kind == LineKind::Added)
                    }
                };
                if keep {
                    expected.push(line.content.clone());
                }
            }
            expected.extend(before[old..].iter().cloned());
            let patch = repo.reader().partial_patch(area, FILE, &selected).unwrap();
            let user = Git {
                program: "git".into(),
                env: TerminalEnv::default(),
                root: repo.root().to_path_buf(),
            };
            let action = GitAction::Patch {
                patch: patch.unwrap(),
                reverse: area == Staged,
            };
            user.run(&action).unwrap();
            assert_eq!(
                repo.index_text(FILE),
                text(&expected),
                "round {round} {area:?}"
            );
        }
    }
}

impl Repo {
    /// Discards the lines named by `wanted`, then says what the file holds.
    fn discard(&self, wanted: &[&str]) -> Result<Vec<u8>, ReadError> {
        let lines = self.lines(Unstaged, FILE).into_iter();
        let selected: Vec<DiffLine> = lines
            .filter(|(name, _)| wanted.contains(&name.as_str()))
            .map(|(_, line)| line)
            .collect();
        assert_eq!(selected.len(), wanted.len(), "{wanted:?} not in the diff");
        let content = self.reader().without_lines(FILE, &selected)?;
        let content = content.expect("a part of the change");
        assert_eq!(content.before, self.disk());
        Ok(content.after)
    }

    fn disk(&self) -> Vec<u8> {
        std::fs::read(self.root().join(FILE)).unwrap()
    }
}

#[test]
fn only_the_selected_lines_are_discarded() {
    let repo = repo(FILE, Some("1\n2\n3\n4\n"), "1\ntwo\n3\nnew\n");
    let after = |wanted: &[&str]| String::from_utf8(repo.discard(wanted).unwrap()).unwrap();
    assert_eq!(after(&["+two", "-2"]), "1\n2\n3\nnew\n");
    assert_eq!(after(&["+two"]), "1\n3\nnew\n");
    assert_eq!(after(&["-4"]), "1\ntwo\n3\n4\nnew\n");
}

#[test]
fn lines_far_apart_are_discarded_together() {
    let text: String = (0..60).map(|i| format!("{i}\n")).collect();
    let changed = text
        .replace("\n5\n", "\n")
        .replace("\n50\n", "\nfifty\nmore\n");
    let repo = repo(FILE, Some(&text), &changed);
    let after = repo.discard(&["-5", "+more"]).unwrap();
    let expected = text.replace("\n50\n", "\nfifty\n");
    assert_eq!(String::from_utf8(after).unwrap(), expected);
}

#[test]
fn a_new_file_without_its_lines_is_empty() {
    let repo = repo(FILE, None, "1\n2\n");
    assert_eq!(repo.discard(&["+1", "+2"]).unwrap(), b"");
    assert_eq!(repo.discard(&["+1"]).unwrap(), b"2\n");
}

#[test]
fn discarding_the_whole_change_is_left_to_git() {
    let repo = repo(FILE, Some("1\n"), "one\n");
    let lines = repo.lines(Unstaged, FILE).into_iter();
    let lines: Vec<DiffLine> = lines.map(|(_, line)| line).collect();
    let content = repo.reader().without_lines(FILE, &lines).unwrap();
    assert_eq!(content, None);
}

#[test]
fn the_line_endings_of_the_disk_stay() {
    let repo = repo(FILE, Some("1\n2\n3\n"), "1\r\ntwo\r\n3\r\nfour\r\n");
    git(repo.root(), &["config", "core.autocrlf", "true"]);
    let after = repo.discard(&["-2", "+two"]).unwrap();
    assert_eq!(after, b"1\r\n2\r\n3\r\nfour\r\n");
}

#[test]
fn a_line_without_newline_never_ends_up_in_the_middle() {
    let repo = repo(FILE, Some("1\n2"), "1\n2\n3");
    let refused = repo.discard(&["-2"]);
    assert!(matches!(refused, Err(ReadError::NotSplittable(_))));
    assert_eq!(repo.discard(&["+3"]).unwrap(), b"1\n2\n");
}

#[test]
fn a_part_of_a_deleted_file_does_not_come_back() {
    let repo = repo(FILE, Some("1\n2\n"), "");
    std::fs::remove_file(repo.root().join(FILE)).unwrap();
    let refused = repo.discard(&["-1"]);
    assert!(matches!(refused, Err(ReadError::NotSplittable(_))));
}
