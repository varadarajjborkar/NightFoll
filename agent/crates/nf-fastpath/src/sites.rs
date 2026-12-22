//! Brand to domain matching without any network: a hand-written table of
//! service names ("google calendar") and the vendored Tranco top sites.
//!
//! A spoken name matches exactly (after squashing case, spaces and
//! punctuation) or, for long names only, within one edit of a single site.
//! Ordinary English words (door, apple) must rank near the top of the list
//! before they count as a site name, so "open the door" never becomes a URL.

use std::collections::HashMap;
use std::sync::OnceLock;

const SITES: &str = include_str!("../data/sites.tsv");
const BRANDS: &str = include_str!("../data/brands.tsv");

/// Best rank an English word may have and still be taken as a site name.
const DICT_MAX_RANK: u32 = 2000;
/// Fuzzy matching only looks at sites ranked this well.
const FUZZY_MAX_RANK: u32 = 12000;
/// Shortest spoken name that may match fuzzily.
const FUZZY_MIN_LEN: usize = 8;

/// How a site name was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteTier {
    /// The hand-written service table.
    Brand,
    /// Exact squashed label of a top site.
    Exact,
    /// Within one edit of exactly one top site.
    Fuzzy,
}

/// A resolved site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteHit {
    /// Registrable domain or service host, without scheme.
    pub domain: String,
    /// How it matched.
    pub tier: SiteTier,
}

struct Entry {
    domain: &'static str,
    rank: u32,
    dict: bool,
}

struct Index {
    by_label: HashMap<&'static str, Entry>,
    by_first: HashMap<u8, Vec<&'static str>>,
    brands: HashMap<String, &'static str>,
}

fn index() -> &'static Index {
    static I: OnceLock<Index> = OnceLock::new();
    I.get_or_init(|| {
        let mut by_label = HashMap::with_capacity(SITES.len() / 30);
        let mut by_first: HashMap<u8, Vec<&'static str>> = HashMap::new();
        for line in SITES.lines() {
            let mut f = line.split('\t');
            let (Some(label), Some(domain), Some(rank), Some(dict)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let rank: u32 = rank.parse().unwrap_or(u32::MAX);
            if rank <= FUZZY_MAX_RANK && label.len() >= FUZZY_MIN_LEN - 1 {
                by_first.entry(label.as_bytes()[0]).or_default().push(label);
            }
            by_label.insert(
                label,
                Entry {
                    domain,
                    rank,
                    dict: dict == "1",
                },
            );
        }
        let mut brands = HashMap::new();
        for line in BRANDS.lines() {
            if let Some((k, v)) = line.split_once('\t') {
                brands.insert(k.to_string(), v);
            }
        }
        Index {
            by_label,
            by_first,
            brands,
        }
    })
}

/// Build the index now (about 3 ms) instead of on the first request.
pub fn warm() {
    let _ = index();
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn spaced(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn within_one_edit(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut i = 0;
    while i < short.len() && short[i] == long[i] {
        i += 1;
    }
    if a.len() == b.len() {
        // one substitution, or one adjacent transposition
        if short[i + 1..] == long[i + 1..] {
            return true;
        }
        return i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..];
    }
    short[i..] == long[i + 1..]
}

/// Whether `host` (with or without `www.`) is a domain in the vendored site tables.
pub fn known_domain(host: &str) -> bool {
    static DOMAINS: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    let set = DOMAINS.get_or_init(|| {
        let idx = index();
        idx.brands
            .values()
            .copied()
            .chain(idx.by_label.values().map(|e| e.domain))
            .collect()
    });
    let h = host.to_ascii_lowercase();
    set.contains(h.trim_start_matches("www."))
}

/// Look `spoken` up. `fuzzy` allows the one-edit tier.
pub fn lookup(spoken: &str, fuzzy: bool) -> Option<SiteHit> {
    let idx = index();
    let spaced_key = spaced(spoken);
    if let Some(d) = idx.brands.get(&spaced_key) {
        return Some(SiteHit {
            domain: (*d).to_string(),
            tier: SiteTier::Brand,
        });
    }
    let key = squash(spoken);
    if key.len() < 3 || key.len() > 30 {
        return None;
    }
    if let Some(e) = idx.by_label.get(key.as_str()) {
        let limit = if e.dict { DICT_MAX_RANK } else { u32::MAX };
        if e.rank <= limit {
            return Some(SiteHit {
                domain: e.domain.to_string(),
                tier: SiteTier::Exact,
            });
        }
        return None;
    }
    if !fuzzy || key.len() < FUZZY_MIN_LEN {
        return None;
    }
    let mut found: Option<&'static str> = None;
    for label in idx.by_first.get(&key.as_bytes()[0])? {
        if label.len() >= FUZZY_MIN_LEN - 1
            && within_one_edit(key.as_bytes(), label.as_bytes())
            && !idx.by_label[label].dict
        {
            if found.is_some() {
                return None; // two candidates: not sure
            }
            found = Some(label);
        }
    }
    found.map(|l| SiteHit {
        domain: idx.by_label[l].domain.to_string(),
        tier: SiteTier::Fuzzy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str, fuzzy: bool) -> Option<String> {
        lookup(s, fuzzy).map(|h| h.domain)
    }

    #[test]
    fn brands_and_labels() {
        assert_eq!(
            d("google calendar", false).as_deref(),
            Some("calendar.google.com")
        );
        assert_eq!(d("Gmail", false).as_deref(), Some("mail.google.com"));
        assert_eq!(d("flipkart", false).as_deref(), Some("flipkart.com"));
        assert_eq!(d("hugging face", false).as_deref(), Some("huggingface.co"));
        assert_eq!(d("amazon", false).as_deref(), Some("amazon.com"));
        assert_eq!(d("arxiv", false).as_deref(), Some("arxiv.org"));
    }

    #[test]
    fn english_words_need_a_top_rank() {
        assert_eq!(d("door", true), None);
        assert_eq!(d("table", false), None);
    }

    #[test]
    fn fuzzy_is_strict() {
        assert_eq!(d("flipkartt", true).as_deref(), Some("flipkart.com"));
        assert_eq!(d("flipkartt", false), None);
        assert_eq!(d("flipkar", true), None); // too short to guess
        assert_eq!(d("flipkart", false).as_deref(), Some("flipkart.com"));
    }

    #[test]
    fn edit_distance() {
        assert!(within_one_edit(b"abcdefgh", b"abcdefgh"));
        assert!(within_one_edit(b"abcdefgh", b"abcdefg"));
        assert!(within_one_edit(b"abcdefgh", b"abdcefgh"));
        assert!(within_one_edit(b"abcdefgh", b"abcdxfgh"));
        assert!(!within_one_edit(b"abcdefgh", b"abcdxxgh"));
    }
}
