//! Is a request open-ended, and what is the short query inside it?

use super::Kind;

/// What the user wants done with the thing found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Open or show it.
    Open,
    /// Play, watch or listen to it.
    Play,
    /// Find it (stop on the results).
    Find,
}

/// Facts about the target that are not search words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hints {
    /// A file extension ("pdf").
    pub ext: Option<String>,
    /// The target is at most this many days old ("yesterday" is 2, "today" 1, "last week" 8).
    pub max_age_days: Option<f64>,
    /// "cheapest", "best", "latest": the ranking word.
    pub superlative: Option<String>,
    /// The target is near the user ("nearby").
    pub nearby: bool,
}

/// An open-ended request, taken apart.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenEnded {
    /// The verb.
    pub verb: Verb,
    /// What kind of thing, when the words say.
    pub kind: Option<Kind>,
    /// The source the user named ("youtube", "amazon", "mail"), when they did.
    pub site: Option<String>,
    /// The domain of a named site that has no adapter of its own: searched through the web with
    /// `site:domain`.
    pub site_host: Option<String>,
    /// The short query for the search box.
    pub query: String,
    /// Words that must match for a result to be the one: the query without generic words.
    pub must: Vec<String>,
    /// Non-word facts.
    pub hints: Hints,
}

const VERBS: &[(&[&str], Verb)] = &[
    (&["pull", "up"], Verb::Open),
    (&["bring", "up"], Verb::Open),
    (&["look", "up"], Verb::Find),
    (&["look", "for"], Verb::Find),
    (&["go", "to"], Verb::Open),
    (&["take", "me", "to"], Verb::Open),
    (&["listen", "to"], Verb::Play),
    (&["show", "me"], Verb::Open),
    (&["find", "me"], Verb::Find),
    (&["get", "me"], Verb::Find),
    (&["open"], Verb::Open),
    (&["show"], Verb::Open),
    (&["read"], Verb::Open),
    (&["play"], Verb::Play),
    (&["watch"], Verb::Play),
    (&["find"], Verb::Find),
    (&["get"], Verb::Find),
    (&["locate"], Verb::Find),
];

const OPENERS: &[&[&str]] = &[
    &["i", "want", "to"],
    &["i", "wanna"],
    &["i'd", "like", "to"],
    &["i", "would", "like", "to"],
    &["i", "need", "to"],
    &["can", "you"],
    &["could", "you"],
    &["would", "you"],
    &["will", "you"],
    &["let's"],
    &["please"],
    &["okay"],
    &["ok"],
    &["hey"],
    &["so"],
    &["uh"],
    &["um"],
    &["now"],
];

const DETERMINERS: &[&str] = &[
    "the", "that", "this", "those", "these", "a", "an", "some", "any", "my",
];

/// Words that carry no search meaning.
const STOP: &[&str] = &[
    "the", "that", "this", "those", "these", "a", "an", "some", "any", "of", "my", "me", "i", "to",
    "for", "from", "by", "about", "with", "in", "on", "at", "and", "is", "was", "it", "which",
    "who", "where", "when", "one", "please", "i'd", "i've", "have", "has", "had", "up", "out",
    "there", "called", "named", "titled", "whose", "what", "how", "did", "do", "does", "got",
    "get", "got", "just", "uh", "um", "like", "kind",
];

/// Descriptors: a request that has one describes its target.
const MARKERS: &[&str] = &[
    "of",
    "about",
    "by",
    "from",
    "with",
    "that",
    "which",
    "who",
    "where",
    "nearby",
    "near",
    "cheapest",
    "cheaper",
    "best",
    "latest",
    "newest",
    "oldest",
    "top",
    "new",
    "last",
    "yesterday",
    "today",
    "recent",
    "recently",
    "downloaded",
    "received",
    "sent",
    "saved",
    "i",
    "my",
    "called",
    "named",
    "titled",
    "for",
    "when",
];

/// Nouns that say what kind of thing: noun, kind, whether the noun is dropped from the query.
const NOUNS: &[(&str, Kind, bool)] = &[
    ("video", Kind::Video, true),
    ("videos", Kind::Video, true),
    ("clip", Kind::Video, true),
    ("trailer", Kind::Video, false),
    ("song", Kind::Song, true),
    ("songs", Kind::Song, true),
    ("track", Kind::Song, true),
    ("album", Kind::Song, false),
    ("music", Kind::Song, true),
    ("email", Kind::Email, true),
    ("mail", Kind::Email, true),
    ("emails", Kind::Email, true),
    ("message", Kind::Message, true),
    ("chat", Kind::Message, true),
    ("pdf", Kind::File, true),
    ("file", Kind::File, true),
    ("document", Kind::File, true),
    ("doc", Kind::File, true),
    ("spreadsheet", Kind::File, true),
    ("folder", Kind::File, true),
    ("photo", Kind::Photo, true),
    ("picture", Kind::Photo, true),
    ("image", Kind::Photo, true),
    ("screenshot", Kind::Photo, true),
    ("setting", Kind::Setting, true),
    ("settings", Kind::Setting, true),
    ("article", Kind::Page, true),
    ("page", Kind::Page, true),
    ("website", Kind::Page, true),
    ("site", Kind::Page, true),
    ("cafe", Kind::Place, false),
    ("restaurant", Kind::Place, false),
    ("pharmacy", Kind::Place, false),
    ("hotel", Kind::Place, false),
    ("shop", Kind::Place, false),
    ("store", Kind::Place, false),
    ("atm", Kind::Place, false),
    ("petrol", Kind::Place, false),
    ("gym", Kind::Place, false),
];

const SUPERLATIVES: &[&str] = &[
    "cheapest", "cheaper", "best", "latest", "newest", "oldest", "top", "most",
];
const SHOPPING: &[&str] = &["cheapest", "cheaper", "price", "buy", "deal", "discount"];

fn starts_with(ws: &[String], pat: &[&str]) -> bool {
    ws.len() > pat.len() && ws.iter().zip(pat).all(|(a, b)| a == b)
}

fn tokens(text: &str) -> Vec<String> {
    text.replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Parse a request. `site_names` are the spoken names of the sources the caller can search
/// ("youtube", "amazon"); `is_named` says whether a phrase is the exact name of an app, site or
/// contact (then the request is not open-ended).
pub fn detect(
    text: &str,
    site_names: &[&str],
    is_named: &dyn Fn(&str) -> bool,
) -> Option<OpenEnded> {
    detect_with(text, site_names, is_named, &|_| None)
}

/// Like [`detect`], and `host_of` gives the domain of a site name the table does not hold, so
/// "the video about X on vimeo" or "that thread on hacker news" search that site anyway.
pub fn detect_with(
    text: &str,
    site_names: &[&str],
    is_named: &dyn Fn(&str) -> bool,
    host_of: &dyn Fn(&str) -> Option<String>,
) -> Option<OpenEnded> {
    let mut ws = tokens(text);
    // Peel openers ("could you please ...").
    loop {
        let n = OPENERS
            .iter()
            .find(|o| starts_with(&ws, o))
            .map(|o| o.len());
        match n {
            Some(n) => {
                ws.drain(..n);
            }
            None => break,
        }
    }
    let (vlen, verb) = VERBS
        .iter()
        .find(|(p, _)| starts_with(&ws, p))
        .map(|(p, v)| (p.len(), *v))?;
    let mut obj: Vec<String> = ws[vlen..].to_vec();
    // "on youtube", "in mail", "from amazon" at the end names the source.
    let mut site = None;
    let mut site_host = None;
    for cut in (1..obj.len()).rev() {
        if matches!(
            obj[cut - 1].as_str(),
            "on" | "in" | "from" | "at" | "via" | "using" | "inside"
        ) {
            let tail = obj[cut..].join(" ");
            let tail = tail.trim_start_matches("the ").to_string();
            if let Some(s) = site_names.iter().find(|s| **s == tail) {
                site = Some((*s).to_string());
                obj.truncate(cut - 1);
                break;
            }
            if let Some(h) = host_of(&tail) {
                site_host = Some(h);
                obj.truncate(cut - 1);
                break;
            }
        }
    }
    if obj.is_empty() {
        return None;
    }
    let had_determiner = DETERMINERS.contains(&obj[0].as_str());
    let mut kind = None;
    for w in &obj {
        if let Some((_, k, _)) = NOUNS.iter().find(|(n, _, _)| n == w) {
            kind = Some(*k);
            break;
        }
    }
    let mut hints = Hints::default();
    let mut content: Vec<String> = Vec::new();
    let mut marker = false;
    let mut i = 0;
    while i < obj.len() {
        let w = obj[i].as_str();
        if MARKERS.contains(&w) {
            marker = true;
        }
        match w {
            "yesterday" => hints.max_age_days = Some(2.0),
            "today" => hints.max_age_days = Some(1.0),
            "recently" | "recent" => hints.max_age_days = Some(14.0),
            "nearby" | "near" => hints.nearby = true,
            "last" if obj.get(i + 1).is_some_and(|n| n == "week") => {
                hints.max_age_days = Some(8.0);
                i += 1;
            }
            "last" if obj.get(i + 1).is_some_and(|n| n == "month") => {
                hints.max_age_days = Some(32.0);
                i += 1;
            }
            "pdf" | "docx" | "xlsx" | "pptx" | "csv" | "txt" | "zip" | "png" | "jpg" | "jpeg" => {
                hints.ext = Some(w.to_string());
            }
            _ => {}
        }
        if SUPERLATIVES.contains(&w) && hints.superlative.is_none() {
            hints.superlative = Some(w.to_string());
        }
        let is_noun = NOUNS.iter().any(|(n, _, d)| *n == w && *d);
        let time_word = matches!(
            w,
            "yesterday"
                | "today"
                | "recently"
                | "recent"
                | "nearby"
                | "near"
                | "downloaded"
                | "received"
                | "sent"
                | "saved"
                | "week"
                | "month"
        );
        if !STOP.contains(&w) && !is_noun && !time_word {
            content.push(w.to_string());
        }
        i += 1;
    }
    // Keep non-dropped kind nouns ("cafe") as content, already kept above; superlatives stay in
    // the query for shopping (they steer the site's own sort) but not in the must-match words.
    if content.is_empty() && hints.ext.is_none() && hints.max_age_days.is_none() && !hints.nearby {
        return None;
    }
    let phrase = content.join(" ");
    if is_named(&phrase) || content.iter().any(|w| content.len() == 1 && is_named(w)) {
        return None;
    }
    // A target that is described: a descriptor, a kind noun or a determiner, and enough words.
    let described = marker || kind.is_some() || had_determiner;
    let enough = content.len() >= 2 || kind.is_some() || hints.superlative.is_some();
    if !(described && enough) {
        return None;
    }
    let must: Vec<String> = content
        .iter()
        .filter(|w| !SUPERLATIVES.contains(&w.as_str()) && !SHOPPING.contains(&w.as_str()))
        .cloned()
        .collect();
    let mut q: Vec<String> = content.iter().take(10).cloned().collect();
    if kind == Some(Kind::Place) && hints.nearby {
        q.push("near me".into());
    }
    let kind = kind.or_else(|| {
        if content.iter().any(|w| SHOPPING.contains(&w.as_str()))
            || hints.superlative.as_deref() == Some("cheapest")
        {
            Some(Kind::Product)
        } else {
            None
        }
    });
    Some(OpenEnded {
        verb,
        kind,
        site,
        site_host,
        query: q.join(" "),
        must,
        hints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITES: &[&str] = &[
        "youtube", "amazon", "mail", "spotify", "google", "maps", "finder",
    ];

    fn d(t: &str) -> Option<OpenEnded> {
        detect(t, SITES, &|n| {
            matches!(n, "whatsapp" | "safari" | "alex rao")
        })
    }

    #[test]
    fn the_video_example() {
        let o = d("open the video of Speed reaching 1 million subscribers").unwrap();
        assert_eq!(o.kind, Some(Kind::Video));
        assert_eq!(o.query, "speed reaching 1 million subscribers");
        assert_eq!(o.verb, Verb::Open);
    }

    #[test]
    fn described_targets_of_many_kinds() {
        let o = d("play that song by Arijit Singh about rain").unwrap();
        assert_eq!((o.kind, o.verb), (Some(Kind::Song), Verb::Play));
        assert_eq!(o.query, "arijit singh rain");
        let o = d("find the cheapest charger").unwrap();
        assert_eq!(o.kind, Some(Kind::Product));
        assert_eq!(o.hints.superlative.as_deref(), Some("cheapest"));
        assert_eq!(o.must, vec!["charger"]);
        let o = d("open the email from my professor about the deadline").unwrap();
        assert_eq!(o.kind, Some(Kind::Email));
        assert_eq!(o.query, "professor deadline");
        let o = d("open the PDF I downloaded yesterday").unwrap();
        assert_eq!(o.hints.ext.as_deref(), Some("pdf"));
        assert_eq!(o.hints.max_age_days, Some(2.0));
        let o = d("find a cafe nearby").unwrap();
        assert_eq!(o.kind, Some(Kind::Place));
        assert!(o.hints.nearby);
        let o = d("open the settings for night mode").unwrap();
        assert_eq!(o.kind, Some(Kind::Setting));
        assert_eq!(o.query, "night mode");
    }

    #[test]
    fn a_named_source_is_split_off() {
        let o = d("could you please play the video of rain sounds on YouTube").unwrap();
        assert_eq!(o.site.as_deref(), Some("youtube"));
        assert_eq!(o.query, "rain sounds");
        let o = d("find the cheapest usb c cable on amazon").unwrap();
        assert_eq!(o.site.as_deref(), Some("amazon"));
        assert!(!o.query.contains("amazon"));
    }

    #[test]
    fn exact_names_and_bare_requests_are_not_open_ended() {
        assert!(d("open Safari").is_none());
        assert!(d("open WhatsApp").is_none());
        assert!(d("open the WhatsApp").is_none());
        assert!(d("open the video").is_none());
        assert!(d("go to Alex Rao").is_none());
        assert!(d("close the tab").is_none());
        assert!(d("volume down").is_none());
    }
}
