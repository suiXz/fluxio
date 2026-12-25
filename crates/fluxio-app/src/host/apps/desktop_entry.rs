//! A file that describes an application to the desktops of Linux.
//! <https://specifications.freedesktop.org/desktop-entry/latest/>

use std::collections::HashMap;

use super::{Arg, Target};

/// What the file says of the application.
pub struct DesktopEntry(HashMap<String, String>);

impl DesktopEntry {
    /// Reads the first group: the next ones are other things the application can do.
    pub fn read(text: &str) -> Self {
        let lines = text.lines().map(str::trim);
        let group = lines
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            .take_while(|line| !line.starts_with('['));
        let values = group
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim_end().to_owned(), plain(value.trim_start())));
        Self(values.collect())
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn is(&self, key: &str) -> bool {
        self.text(key) == Some("true")
    }

    pub fn is_one_of(&self, categories: &[&str]) -> bool {
        let own = self.text("Categories").unwrap_or_default();
        own.split(';')
            .any(|category| categories.contains(&category))
    }

    /// Its name in this language, if it has one there.
    pub fn name(&self, language: &str) -> Option<&str> {
        self.text(&format!("Name[{language}]"))
            .or_else(|| self.text("Name"))
    }

    /// The program it starts.
    pub fn program(&self) -> Option<String> {
        let program = self.command()?.into_iter().next()?;
        program.text.into_string().ok()
    }

    /// The program and its arguments.
    pub(super) fn command(&self) -> Option<Vec<Arg>> {
        let mut address = false;
        let mut command = Vec::new();
        for word in words(self.text("Exec")?)? {
            // Flatpak only lends the file to the application if its address is between these.
            address = word == "@@u" || address && word != "@@";
            command.extend(argument(
                &word,
                if address {
                    Target::Address
                } else {
                    Target::Path
                },
            ));
        }
        Some(command)
    }
}

/// A value without its escapes. An unknown one stays, for the command that can have its own.
fn plain(value: &str) -> String {
    let mut plain = String::with_capacity(value.len());
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            plain.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => plain.push(' '),
            Some('n') => plain.push('\n'),
            Some('t') => plain.push('\t'),
            Some('r') => plain.push('\r'),
            Some('\\') => plain.push('\\'),
            other => plain.extend(['\\'].into_iter().chain(other)),
        }
    }
    plain
}

/// The words of a command, without their quotes; `None` when a quote is never closed.
fn words(command: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut letters = command.chars().peekable();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            (None, _) if letter.is_whitespace() => words.extend(word.take()),
            (None, '\\') => word.get_or_insert_default().push(letters.next()?),
            (Some('"'), '\\') if letters.peek().is_some_and(|next| "\"`$\\".contains(*next)) => {
                word.get_or_insert_default().extend(letters.next());
            }
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// A word of the command as an argument; nothing when it only stood for what is not given here.
fn argument(word: &str, target: Target) -> Option<Arg> {
    let mut arg = Arg::default();
    let mut text = String::new();
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '%' => match letters.next() {
                Some('%') => text.push('%'),
                Some('f' | 'F' | 'u' | 'U') => arg.target = Some(target),
                _ => {}
            },
            _ => text.push(letter),
        }
    }
    arg.text = text.into();
    let only_codes = word.starts_with('%') && arg == Arg::default();
    (!only_codes).then_some(arg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(exec: &str) -> Option<Vec<Arg>> {
        DesktopEntry::read(&format!("[Desktop Entry]\nExec={exec}")).command()
    }

    fn texts(exec: &str) -> Vec<String> {
        let args = command(exec).unwrap().into_iter();
        args.map(|arg| arg.text.into_string().unwrap()).collect()
    }

    fn arg(text: &str, target: Target) -> Arg {
        let (text, target) = (text.into(), Some(target));
        Arg { text, target }
    }

    #[test]
    fn only_the_first_group_describes_the_application() {
        let entry = DesktopEntry::read(
            "# made by hand\n\
             [Other]\nName=Other\n\
             [Desktop Entry]\nName = My\\sEditor\nName[fr]=Mon éditeur\n#Name=No\nTerminal=false\n\
             [Desktop Action new]\nName=New Window\nNoDisplay=true\n",
        );
        assert_eq!(entry.name("en"), Some("My Editor"));
        assert_eq!(entry.name("fr"), Some("Mon éditeur"));
        assert!(!entry.is("Terminal") && !entry.is("NoDisplay"));
        assert_eq!(entry.text("Exec"), None);
    }

    #[test]
    fn a_command_is_cut_at_its_spaces_except_between_quotes() {
        assert_eq!(texts("zed --new"), ["zed", "--new"]);
        let quoted = r#""/opt/My Tools/edit"  --title 'a b' "" x\\ y"#;
        assert_eq!(
            texts(quoted),
            ["/opt/My Tools/edit", "--title", "a b", "", "x y"]
        );
        // The one of Emacs, whose dollars and quotes have an escape for the file and one for the quotes.
        let emacs = r#"sh -c "if [ -n \\"\\$*\\" ]; then exec emacsclient \\"\\$@\\"; fi" sh"#;
        assert_eq!(
            texts(emacs),
            [
                "sh",
                "-c",
                r#"if [ -n "$*" ]; then exec emacsclient "$@"; fi"#,
                "sh"
            ]
        );
        assert_eq!(command(r#"edit "never closed"#), None);
    }

    #[test]
    fn a_code_stands_for_the_file_and_the_others_for_nothing() {
        let zed = [Arg::text("zed"), Arg::TARGET];
        for exec in ["zed %f", "zed %F", "zed %u", "zed %U", "zed %i %U %c"] {
            assert_eq!(command(exec).unwrap(), zed, "{exec}");
        }
        assert_eq!(
            command("edit --file=%f 100%%").unwrap(),
            [
                Arg::text("edit"),
                arg("--file=", Target::Path),
                Arg::text("100%")
            ]
        );
    }

    #[test]
    fn flatpak_is_given_the_address_of_the_file() {
        let args = command("flatpak run --file-forwarding dev.zed.Zed @@u %U @@").unwrap();
        assert_eq!(args[5], arg("", Target::Address));
        let args = command("flatpak run --file-forwarding org.gnome.gedit @@ %F @@ %u").unwrap();
        assert_eq!((&args[5], &args[7]), (&Arg::TARGET, &Arg::TARGET));
    }
}
