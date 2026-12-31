//! The git commands run in a repository, kept as long as it is open.

use std::collections::VecDeque;
use std::time::Duration;

use fluxio_core::Timestamp;
use fluxio_git::journal::{CommandEnd, RanCommand};
use rust_i18n::t;

use super::format::lasted;

/// The oldest actions leave beyond this many.
pub const MOST_ENTRIES: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionEnd {
    Done,
    Failed,
    /// By the user.
    Stopped,
}

/// An action of the user, and the commands it took.
#[derive(Clone, Debug)]
pub struct JournalEntry {
    pub id: usize,
    pub name: String,
    pub end: ActionEnd,
    /// Fluxio did it without being asked.
    pub is_automatic: bool,
    /// Never empty.
    pub commands: Vec<RanCommand>,
}

impl JournalEntry {
    pub fn began(&self) -> Option<Timestamp> {
        self.commands.first().map(|command| command.began)
    }

    pub fn lasted(&self) -> Duration {
        self.commands.iter().map(|command| command.lasted).sum()
    }

    /// The commands on a single line.
    pub fn summary(&self) -> String {
        let lines = self.commands.iter().map(|command| command.line.as_str());
        let text = lines.collect::<Vec<_>>().join(", ");
        // A long list of files would be slow to draw, and does not fit anyway.
        let short: String = text.chars().take(300).collect();
        short.replace(['\n', '\r'], " ")
    }

    /// The commands, to be pasted in a terminal.
    pub fn lines(&self) -> String {
        let lines = self.commands.iter().map(|command| command.line.as_str());
        lines.collect::<Vec<_>>().join("\n")
    }

    /// Everything that is known, for somebody else to look into it.
    pub fn whole_text(&self) -> String {
        let commands = self.commands.iter().map(|command| {
            let mut text = format!("$ {}\n", command.whole_line);
            if command.is_cut {
                text.push_str(&format!("({})\n", t!("journal.cut")));
            }
            if !command.said.is_empty() {
                text.push_str(&format!("{}\n", command.said));
            }
            for line in gone_lines(command) {
                text.push_str(&format!("{line}\n"));
            }
            let time = lasted(command.lasted);
            text + &format!("({}, {time})\n", end_text(command.end))
        });
        commands.collect::<Vec<_>>().join("\n")
    }
}

/// Where the remote branches that a fetch took away were, one by line.
pub fn gone_lines(command: &RanCommand) -> impl Iterator<Item = String> {
    command.gone.iter().map(|gone| {
        let commit = gone.commit.short();
        t!("journal.gone", name = gone.name, commit = commit).into_owned()
    })
}

/// How a command ended, in words.
pub fn end_text(end: CommandEnd) -> String {
    match end {
        CommandEnd::Code(code) => t!("journal.end.code", code = code),
        CommandEnd::Stopped => t!("journal.end.stopped"),
        CommandEnd::NotStarted => t!("journal.end.not_started"),
    }
    .into_owned()
}

/// The newest first.
#[derive(Debug, Default)]
pub struct GitJournal {
    entries: VecDeque<JournalEntry>,
    next_id: usize,
}

impl GitJournal {
    /// Keeps an action and gives its number, unless it ended before any command.
    pub fn add(
        &mut self,
        name: String,
        end: ActionEnd,
        is_automatic: bool,
        commands: Vec<RanCommand>,
    ) -> Option<usize> {
        if commands.is_empty() {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push_front(JournalEntry {
            id,
            name,
            end,
            is_automatic,
            commands,
        });
        self.entries.truncate(MOST_ENTRIES);
        Some(id)
    }

    pub fn get(&self, id: usize) -> Option<&JournalEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn shown(&self, only_failures: bool) -> impl Iterator<Item = &JournalEntry> {
        let fits = move |entry: &&JournalEntry| !only_failures || entry.end == ActionEnd::Failed;
        self.entries.iter().filter(fits)
    }
}
