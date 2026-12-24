//! What a spoken search asks for: the words to search and where.
//!
//! "search uh quickly on the YouTube search bar for Marvel Comics?" searches "Marvel Comics" in
//! YouTube's search bar: the words after "for" are the query, the words before it the place, and
//! fillers belong to neither.

/// A parsed search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchAsk {
    /// The words to search, as said.
    pub query: String,
    /// The words that say where, lower case ("on the youtube search bar").
    pub place: Vec<String>,
    /// The words name a search box, or "this page": the search is done in the page in front.
    pub in_box: bool,
}

/// Words that are hesitation anywhere.
const HES: &[&str] = &["uh", "um", "uhh", "umm", "erm", "hmm", "ah", "er"];
/// Words that only say how, between the verb and the place or query.
const HOW: &[&str] = &[
    "quickly", "quick", "just", "please", "now", "also", "again", "once", "me", "up", "kindly",
    "fast", "real", "really", "then",
];
const BOXES: &[&str] = &["bar", "box", "field"];
const PREPS: &[&str] = &["in", "on", "into", "within", "inside"];

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
}

/// Sites and words that make "on X" at the end of a search a place, not part of the query.
const PLACES: &[&str] = &[
    "youtube",
    "google",
    "reddit",
    "twitter",
    "x",
    "amazon",
    "github",
    "wikipedia",
    "linkedin",
    "instagram",
    "facebook",
    "spotify",
    "netflix",
    "flipkart",
    "stackoverflow",
    "bing",
    "duckduckgo",
    "maps",
    "gmail",
];

fn join(words: &[&str]) -> String {
    // "no, how was today": the correction is not part of what is searched.
    let skip = words
        .iter()
        .take_while(|w| matches!(norm(w).as_str(), "no" | "sorry" | "actually" | "wait"))
        .count();
    words[skip.min(words.len().saturating_sub(1))..]
        .join(" ")
        .trim_matches(|c: char| matches!(c, '.' | ',' | '?' | '!' | ';' | ':' | ' '))
        .to_string()
}

/// Cut `words` at the first end of the sentence.
fn sentence<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for w in words {
        out.push(*w);
        if w.ends_with(['.', '?', '!']) {
            break;
        }
    }
    out
}

/// Where "search" is the verb (not the noun of "the search bar"), the first such; else "google".
fn verb_at(words: &[String]) -> Option<usize> {
    let search = (0..words.len()).find(|&i| {
        let w = words[i].as_str();
        let noun = words
            .get(i + 1)
            .is_some_and(|n| BOXES.contains(&n.as_str()))
            || (i > 0
                && matches!(
                    words[i - 1].as_str(),
                    "the" | "a" | "that" | "this" | "youtube" | "google"
                ));
        // "I didn't search anything" reports, it does not ask.
        let denied = i > 0
            && matches!(
                words[i - 1].as_str(),
                "didn't" | "didnt" | "not" | "never" | "don't" | "dont" | "it" | "no"
            );
        (w == "search" && !noun && !denied)
            || (w == "look" && words.get(i + 1).is_some_and(|n| n == "up"))
    });
    search.or_else(|| {
        (0..words.len()).find(|&i| {
            words[i] == "google"
                && (i == 0 || !matches!(words[i - 1].as_str(), "for" | "the" | "on"))
        })
    })
}

/// "youtube dot com" is the address "youtube.com".
pub fn spoken_address(query: &str) -> Option<String> {
    const ENDS: &[&str] = &[
        "com", "org", "net", "in", "io", "ai", "dev", "edu", "gov", "co", "uk", "app",
    ];
    let joined = query.to_lowercase().replace(" dot ", ".").replace(' ', "");
    let ws = query.to_lowercase();
    let only_address = ws
        .split_whitespace()
        .collect::<Vec<_>>()
        .chunks(2)
        .all(|c| c.len() == 1 || c[1] == "dot" || c[1].starts_with('.'));
    let spoken = ws.contains(" dot ") && only_address;
    let typed = !ws.contains(' ') && ws.contains('.');
    let end = joined.rsplit('.').next()?;
    ((spoken || typed) && ENDS.contains(&end) && !joined.starts_with('.')).then_some(joined)
}

/// The name of a site from its host: "www.youtube.com" is "youtube", "amazon.co.uk" is "amazon".
pub fn site_name(host: &str) -> &str {
    let mut l: Vec<&str> = host.split('.').collect();
    l.pop();
    while l.len() > 1
        && l.last()
            .is_some_and(|x| matches!(*x, "co" | "com" | "ac" | "org"))
    {
        l.pop();
    }
    l.last().copied().unwrap_or(host)
}

/// Sites whose search address is known: the name, then the address the words are added to.
const SEARCH: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com/results?search_query="),
    ("google", "https://www.google.com/search?q="),
    ("reddit", "https://www.reddit.com/search/?q="),
    ("amazon", "https://www.amazon.com/s?k="),
    ("github", "https://github.com/search?q="),
    ("wikipedia", "https://en.wikipedia.org/w/index.php?search="),
    ("twitter", "https://x.com/search?q="),
    ("x", "https://x.com/search?q="),
    (
        "linkedin",
        "https://www.linkedin.com/search/results/all/?keywords=",
    ),
    ("stackoverflow", "https://stackoverflow.com/search?q="),
    ("flipkart", "https://www.flipkart.com/search?q="),
    ("bing", "https://www.bing.com/search?q="),
    ("duckduckgo", "https://duckduckgo.com/?q="),
];

fn encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.trim().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The address that searches the site named `name` for `query`, when it is known.
pub fn site_search_url(name: &str, query: &str) -> Option<String> {
    let name = name.to_lowercase();
    let base = SEARCH.iter().find(|(n, _)| *n == name)?.1;
    Some(format!("{base}{}", encode(query)))
}

/// A made-up search address of a known site ("youtube.com/search?query=a") as its real one.
/// `None` when the address is not such a search or is already right.
pub fn real_search_address(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let (head, params) = rest.split_once('?')?;
    let (host, path) = head.split_once('/').unwrap_or((head, ""));
    let name = site_name(host);
    let base = SEARCH.iter().find(|(n, _)| *n == name)?.1;
    let (base_head, key) = base.split_once("://")?.1.split_once('?')?;
    let key = key.trim_end_matches('=');
    let base_path = base_head.split_once('/').map_or("", |(_, p)| p);
    let (k, v) = params
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| {
            matches!(
                *k,
                "q" | "query" | "search" | "search_query" | "k" | "keywords"
            )
        })?;
    // "bing.com/images/search?q=a" is a search of its own, not a wrong address of the first one.
    let own = ["images", "videos", "news", "maps", "shop"]
        .iter()
        .any(|p| path.split('/').any(|x| x == *p));
    let searching =
        !own && (path.is_empty() || path.contains("search") || path.trim_end_matches('/') == "s");
    let right = k == key && path.trim_end_matches('/') == base_path.trim_end_matches('/');
    (searching && !right && !v.is_empty()).then(|| format!("{base}{v}"))
}

/// The words without hesitations and the question mark the recogniser added.
pub fn without_hesitation(text: &str) -> String {
    text.split_whitespace()
        .filter(|w| !HES.contains(&norm(w).as_str()))
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches('?')
        .to_string()
}

/// The search a request asks for, or `None`.
pub fn search_ask(text: &str) -> Option<SearchAsk> {
    let raw: Vec<&str> = text
        .split_whitespace()
        .filter(|w| !HES.contains(&norm(w).as_str()))
        .collect();
    let lc: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    let v = verb_at(&lc)?;
    let box_said = lc
        .windows(2)
        .any(|p| p[0] == "search" && BOXES.contains(&p[1].as_str()));
    let mut tail = sentence(&raw[v + 1..]);
    while tail.first().is_some_and(|w| {
        HOW.contains(&norm(w).as_str()) || (lc[v] == "google" && norm(w) == "search")
    }) {
        tail.remove(0);
    }
    // "search, search for X": the verb said twice.
    while tail.len() > 2 && norm(tail[0]) == lc[v] && norm(tail[1]) == "for" {
        tail.remove(0);
    }
    // "search X at the top", "... at the top of the page": which box, not what.
    let top = tail
        .windows(3)
        .position(|w| norm(w[0]) == "at" && norm(w[1]) == "the" && norm(w[2]) == "top")
        .filter(|&i| {
            i > 0
                && tail[i + 3..].iter().all(|w| {
                    matches!(
                        norm(w).as_str(),
                        "of" | "the" | "page" | "screen" | "window" | "there"
                    )
                })
        });
    if let Some(i) = top {
        tail.truncate(i);
    }
    // "search for X here", "... right here": where, not what.
    let mut here = false;
    while tail.len() > 1 && tail.last().is_some_and(|w| norm(w) == "here") {
        tail.pop();
        here = true;
        if tail.len() > 1 && matches!(norm(tail[tail.len() - 1]).as_str(), "right" | "over" | "in")
        {
            tail.pop();
        }
    }
    if here && tail.len() == 1 && norm(tail[0]) == "for" {
        return None;
    }
    let low: Vec<String> = tail.iter().map(|w| norm(w)).collect();
    if low.is_empty() {
        return None;
    }
    let for_at = low.iter().position(|w| w == "for");
    let is_place = |ws: &[String]| {
        ws.iter().any(|w| {
            BOXES.contains(&w.as_str())
                || PLACES.contains(&w.as_str())
                || matches!(
                    w.as_str(),
                    "page" | "site" | "website" | "here" | "tab" | "app"
                )
        })
    };
    // "... on YouTube" at the end of the query is the place.
    let cut_place = |from: usize| -> (usize, Vec<String>) {
        let p = (from + 1..low.len())
            .rev()
            .find(|&i| PREPS.contains(&low[i].as_str()));
        match p {
            Some(p) if is_place(&low[p + 1..]) && low.len() - p <= 5 => (p, low[p..].to_vec()),
            _ => (low.len(), Vec::new()),
        }
    };
    let (query, place) = match for_at {
        // "search [on the YouTube search bar] for X"
        Some(k) if k == 0 || PREPS.contains(&low[0].as_str()) || is_place(&low[..k]) => {
            let (end, after) = cut_place(k);
            let mut place = low[..k].to_vec();
            place.extend(after);
            (join(&tail[k + 1..end]), place)
        }
        // "search in Marvel Comics" after a search bar was named
        _ if box_said && PREPS.contains(&low[0].as_str()) && low.len() > 1 && !is_place(&low) => {
            (join(&tail[1..]), Vec::new())
        }
        // "search in Marvel Comics": no such place, so the "in" is a slip.
        _ if low[0] == "in" && low.len() > 1 && !is_place(&low) => (join(&tail[1..]), Vec::new()),
        // "search in YouTube X"
        _ if PREPS.contains(&low[0].as_str())
            && low.len() > 2
            && PLACES.contains(&low[1].as_str()) =>
        {
            (join(&tail[2..]), low[..2].to_vec())
        }
        _ => {
            let (end, place) = cut_place(0);
            (join(&tail[..end]), place)
        }
    };
    if query.is_empty() {
        return None;
    }
    let mut place = place;
    if here && place.is_empty() {
        place.push("here".into());
    }
    let in_box = box_said
        || place
            .iter()
            .any(|w| matches!(w.as_str(), "page" | "here") || BOXES.contains(&w.as_str()));
    Some(SearchAsk {
        query,
        place,
        in_box,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_is_what_follows_for_and_the_place_what_comes_before() {
        for (said, query, in_box) in [
            (
                "Could you please search uh quickly on the YouTube search bar for Marvel Comics?",
                "Marvel Comics",
                true,
            ),
            (
                "search on the search bar for Marvel Comics",
                "Marvel Comics",
                true,
            ),
            (
                "um, search just in the Amazon search box for a desk lamp.",
                "a desk lamp",
                true,
            ),
            (
                "search real quick on this page for release notes",
                "release notes",
                true,
            ),
            ("search in YouTube for lofi beats", "lofi beats", false),
            (
                "Okay, search for tensor cores on Reddit.",
                "tensor cores",
                false,
            ),
            ("search for flights to Goa", "flights to Goa", false),
            ("look up the weather in Pune", "the weather in Pune", false),
            (
                "you can see a search bar. Could you search in Marvel Comics?",
                "Marvel Comics",
                true,
            ),
            (
                "in the search box, search vintage cameras",
                "vintage cameras",
                true,
            ),
        ] {
            let a = search_ask(said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((a.query.as_str(), a.in_box), (query, in_box), "{said}");
        }
    }

    #[test]
    fn a_spoken_address_is_an_address_and_a_correction_is_not_searched() {
        for (said, address) in [
            ("youtube dot com", Some("youtube.com")),
            ("docs dot rs dot io", Some("docs.rs.io")),
            ("wikipedia.org", Some("wikipedia.org")),
            ("the dot com bubble of 2000", None),
            ("flights to Goa", None),
        ] {
            assert_eq!(spoken_address(said).as_deref(), address, "{said}");
        }
        let a = search_ask("search on YouTube uh no uh how was uh today?").unwrap();
        assert_eq!(a.query, "how was today");
    }

    #[test]
    fn a_known_site_is_searched_at_its_real_address() {
        assert_eq!(
            real_search_address("youtube.com/search?query=Marvel+Comics").as_deref(),
            Some("https://www.youtube.com/results?search_query=Marvel+Comics")
        );
        for fine in [
            "youtube.com/results?search_query=a",
            "https://www.google.com/search?q=a",
            "https://github.com/search?q=a",
            "example.org/search?query=a",
            "youtube.com/watch?v=abc",
        ] {
            assert_eq!(real_search_address(fine), None, "{fine}");
        }
        assert_eq!(site_name("www.amazon.co.uk"), "amazon");
        assert!(search_ask("I didn't search anything").is_none());
    }

    #[test]
    fn here_is_where_and_not_what() {
        for (said, query) in [
            ("Yeah, search for marvel comics here.", "marvel comics"),
            (
                "I want you to search for mechanical keyboards right here",
                "mechanical keyboards",
            ),
            ("Alright, search search for how was today.", "how was today"),
            ("search for here comes the sun", "here comes the sun"),
            ("please search Brave Browser at the top.", "Brave Browser"),
            (
                "search for life at the top of the world",
                "life at the top of the world",
            ),
        ] {
            assert_eq!(search_ask(said).expect(said).query, query, "{said}");
        }
        assert!(search_ask("search for lofi beats here").unwrap().in_box);
    }

    #[test]
    fn a_search_bar_alone_is_not_a_search() {
        for said in [
            "close the search bar",
            "click on the search box",
            "open YouTube",
        ] {
            assert_eq!(search_ask(said), None, "{said}");
        }
    }
}
