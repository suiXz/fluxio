//! What is new in a version, in a few lines taken from its notes.

/// How many entries are shown: the others are on the page of the version.
const MOST: usize = 5;

/// The first sentence of the first entries, without the marks of Markdown.
pub fn headlines(notes: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    let mut is_inside = false;
    for line in notes.lines() {
        // An entry in another one tells more about it.
        let start = line.strip_prefix("- ").or(line.strip_prefix("* "));
        if let Some(text) = start {
            entries.push(text.trim().into());
            is_inside = true;
        } else if line.trim().is_empty() || line.starts_with('#') || line.trim().starts_with("- ") {
            is_inside = false;
        } else if let Some(entry) = entries.last_mut().filter(|_| is_inside) {
            *entry = format!("{entry} {}", line.trim());
        }
    }
    let entries = entries.iter().map(|entry| first_sentence(&plain(entry)));
    entries.take(MOST).collect()
}

fn first_sentence(text: &str) -> String {
    let end = text.find(". ").unwrap_or(text.len());
    text[..end].trim_end_matches('.').to_owned()
}

/// The text without emphasis, code marks and addresses.
fn plain(text: &str) -> String {
    let text = text.replace("**", "").replace('`', "");
    let mut parts = text.split("](");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let Some((address, after)) = part.split_once(')') else {
            return text;
        };
        if let Some(open) = plain.rfind('[') {
            plain.remove(open);
        }
        let _ = address;
        plain.push_str(after);
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::headlines;

    #[test]
    fn an_entry_is_told_by_its_first_sentence() {
        let notes = "### Added\n\n- **Drag** a commit on a\n  `branch`. It is picked there.\n  - with a key\n- See [the page](https://a.b/c) now.\n\nAnd more.\n";
        assert_eq!(
            headlines(notes),
            ["Drag a commit on a branch", "See the page now"]
        );
    }

    #[test]
    fn long_notes_are_cut_and_empty_ones_give_nothing() {
        assert_eq!(headlines(&"- One\n".repeat(9)).len(), 5);
        assert_eq!(headlines("Nothing in a list."), Vec::<String>::new());
    }
}
