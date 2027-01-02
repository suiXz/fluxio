//! Lists that a service gives page by page.

use fluxio_core::{ForgeError, PullRequest, PullRequests};

/// The most that Bitbucket and Gitea give at once.
const PAGE: usize = 50;
const MOST: usize = 100;

/// Reads the first hundred. `read` gets the number of the page, from 1, and its size; it gives the
/// items, and how many there are in all.
pub(crate) fn in_pages(
    read: impl Fn(usize, usize) -> Result<(Vec<PullRequest>, usize), ForgeError>,
) -> Result<PullRequests, ForgeError> {
    let mut shown = Vec::new();
    for page in 1..=MOST / PAGE {
        let (items, total) = read(page, PAGE)?;
        let is_last = items.is_empty();
        shown.extend(items);
        if is_last || shown.len() >= total {
            return Ok(PullRequests {
                shown,
                has_more: false,
            });
        }
    }
    Ok(PullRequests {
        shown,
        has_more: true,
    })
}
