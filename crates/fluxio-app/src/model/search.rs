use fluxio_core::Commit;

const MIN_HASH_PREFIX: usize = 4;

/// Rows whose summary, author name or email contains the query, or whose hash starts with it.
pub fn find_matches(commits: &[Commit], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let is_hash = query.len() >= MIN_HASH_PREFIX && query.chars().all(|c| c.is_ascii_hexdigit());
    commits
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.summary.to_lowercase().contains(&query)
                || c.author.name.to_lowercase().contains(&query)
                || c.author.email.to_lowercase().contains(&query)
                || (is_hash && c.id.as_str().starts_with(&query))
        })
        .map(|(row, _)| row)
        .collect()
}

/// Results of a search and the one currently shown; `current` indexes `matches`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchState {
    pub query: String,
    pub matches: Vec<usize>,
    pub current: Option<usize>,
}

impl SearchState {
    pub fn new(commits: &[Commit], query: &str) -> Self {
        let matches = find_matches(commits, query);
        let current = (!matches.is_empty()).then_some(0);
        Self {
            query: query.to_owned(),
            matches,
            current,
        }
    }

    pub fn next(&mut self) {
        if let Some(current) = self.current {
            self.current = Some((current + 1) % self.matches.len());
        }
    }

    pub fn previous(&mut self) {
        if let Some(current) = self.current {
            self.current = Some((current + self.matches.len() - 1) % self.matches.len());
        }
    }

    pub fn current_row(&self) -> Option<usize> {
        self.current.map(|i| self.matches[i])
    }
}
