//! Public Suffix List lookup (ICANN section only).
//!
//! The list is vendored in `data/psl_icann.txt` (Mozilla Public License 2.0,
//! see `data/DATA.md`). A host is a valid web address when it ends in a known
//! public suffix and has at least one more label in front of it.

use std::collections::HashSet;
use std::sync::OnceLock;

const RAW: &str = include_str!("../data/psl_icann.txt");

struct Rules {
    exact: HashSet<&'static str>,
    wildcard: HashSet<&'static str>,
    exception: HashSet<&'static str>,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = Rules {
            exact: HashSet::with_capacity(8192),
            wildcard: HashSet::new(),
            exception: HashSet::new(),
        };
        for line in RAW.lines() {
            if let Some(x) = line.strip_prefix("*.") {
                r.wildcard.insert(x);
            } else if let Some(x) = line.strip_prefix('!') {
                r.exception.insert(x);
            } else if !line.is_empty() {
                r.exact.insert(line);
            }
        }
        r
    })
}

/// Number of labels in the public suffix of `host` (lowercase, no trailing dot).
fn suffix_labels(host: &str) -> usize {
    let r = rules();
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    let mut best = 1; // the default rule "*"
    for i in 0..n {
        let cand = labels[i..].join(".");
        let len = n - i;
        if r.exception.contains(cand.as_str()) {
            return len - 1;
        }
        if r.exact.contains(cand.as_str()) {
            best = best.max(len);
        }
        if i + 1 < n {
            let parent = labels[i + 1..].join(".");
            if r.wildcard.contains(parent.as_str()) {
                best = best.max(len);
            }
        }
    }
    best
}

/// Whether `suffix` (for example `co.in`) is a listed public suffix.
#[cfg(test)]
pub fn is_public_suffix(suffix: &str) -> bool {
    let r = rules();
    r.exact.contains(suffix)
        || suffix
            .split_once('.')
            .is_some_and(|(_, p)| r.wildcard.contains(p))
}

/// The registrable domain of `host` when the host ends in a listed suffix and
/// has a label in front of it, else `None`. Unknown top level domains do not
/// count: "door.zzzz" is not a web address.
pub fn registrable(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.');
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| !valid_label(l)) {
        return None;
    }
    let tld = labels[labels.len() - 1];
    if !rules().exact.contains(tld) {
        return None;
    }
    let s = suffix_labels(host);
    if s >= labels.len() {
        return None;
    }
    Some(labels[labels.len() - s - 1..].join("."))
}

fn valid_label(l: &str) -> bool {
    !l.is_empty()
        && l.len() <= 63
        && !l.starts_with('-')
        && !l.ends_with('-')
        && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrable_domains() {
        assert_eq!(registrable("youtube.com").as_deref(), Some("youtube.com"));
        assert_eq!(registrable("www.python.org").as_deref(), Some("python.org"));
        assert_eq!(registrable("foo.co.in").as_deref(), Some("foo.co.in"));
        assert_eq!(
            registrable("a.b.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(registrable("msrit.edu").as_deref(), Some("msrit.edu"));
    }

    #[test]
    fn rejects_non_addresses() {
        assert_eq!(registrable("co.in"), None);
        assert_eq!(registrable("com"), None);
        assert_eq!(registrable("door.zzzz"), None);
        assert_eq!(registrable("bad_label.com"), None);
        assert_eq!(registrable("-x.com"), None);
        assert!(is_public_suffix("co.in"));
        assert!(!is_public_suffix("flipkart"));
    }
}
