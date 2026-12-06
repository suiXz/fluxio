# Changelog

All notable changes to Fluxio are listed here. Versions follow [Semantic Versioning](https://semver.org);
while Fluxio is in 0.x, a minor version brings new features and a patch version only fixes.

## [0.2.0] - 2026-12-06

### Added

- The interface is now in English by default, with French available.
- A Settings window (⌘, or *Fluxio > Settings…*) to choose the interface language. The change
  applies at once to the menus and every open window, and is remembered between launches.
- Dates follow the language: "5 min ago", "Jan 5, 2026" in English; "il y a 5 min", "05/01/2026"
  in French.
- A *Translations* section in the README explains how to add a language.

## [0.1.0] - 2026-12-06

First public version.

### Added

- Commit graph with colored lanes, merges, octopus merges and orphan branches.
- Branch and tag column; stashes drawn as dashed boxes linked to their commit.
- Side panel with branches in folders, remotes, stashes and tags, with a filter.
- Commit details and a diff viewer with syntax highlighting and hunk navigation.
- Search by message, author, email or hash.
- Optional Author, Date and SHA columns, zoom, and live refresh when the repository changes.

[0.2.0]: https://github.com/suiXz/fluxio/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/suiXz/fluxio/releases/tag/v0.1.0
