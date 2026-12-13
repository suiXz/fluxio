//! Tag names read as versions: sorted newest first, and the next one proposed.

use std::cmp::Ordering;

/// A name like `v1.4.2` or `1.4.2-rc.1`: prefix, numbers, then what follows a `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version<'a> {
    pub prefix: &'a str,
    pub numbers: Vec<u64>,
    pub pre: Option<&'a str>,
}

/// Reads a tag name as a version, if it is one: letters, then at least two numbers.
pub fn parse(name: &str) -> Option<Version<'_>> {
    let start = name.find(|c: char| c.is_ascii_digit())?;
    let (prefix, rest) = name.split_at(start);
    if !prefix.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (rest, None),
    };
    let numbers: Option<Vec<u64>> = core.split('.').map(|part| part.parse().ok()).collect();
    let numbers = numbers.filter(|numbers| numbers.len() >= 2)?;
    Some(Version {
        prefix,
        numbers,
        pre,
    })
}

/// Order of the tags in a list: versions first, newest on top, then other names alphabetically.
pub fn newest_first(a: &str, b: &str) -> Ordering {
    match (parse(a), parse(b)) {
        (Some(va), Some(vb)) => compare(&vb, &va).then_with(|| a.cmp(b)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

/// Older first; a pre-release comes before its release, as semver says.
fn compare(a: &Version<'_>, b: &Version<'_>) -> Ordering {
    let width = a.numbers.len().max(b.numbers.len());
    let number = |v: &Version<'_>, i: usize| v.numbers.get(i).copied().unwrap_or(0);
    (0..width)
        .map(|i| number(a, i).cmp(&number(b, i)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
        .then_with(|| match (a.pre, b.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(pa), Some(pb)) => compare_pre(pa, pb),
        })
}

/// `rc.2` before `rc.10`: numeric parts by value, the rest as text.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut pa = a.split('.');
    let mut pb = b.split('.');
    loop {
        match (pa.next(), pb.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    _ => x.cmp(y),
                };
                if order.is_ne() {
                    return order;
                }
            }
        }
    }
}

/// Next minor version after `name`, with the same prefix and number of parts: `v1.4.2` → `v1.5.0`.
pub fn next_minor(name: &str) -> Option<String> {
    let version = parse(name)?;
    let numbers: Vec<String> = version
        .numbers
        .iter()
        .enumerate()
        .map(|(i, n)| match i {
            0 => n.to_string(),
            1 => (n + 1).to_string(),
            _ => "0".to_owned(),
        })
        .collect();
    Some(format!("{}{}", version.prefix, numbers.join(".")))
}
