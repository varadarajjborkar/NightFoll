//! The user's own bookmarks as a source of site names.
//!
//! Chrome and Edge keep bookmarks in a plain JSON file per profile
//! (`Bookmarks`). The file is read once at start, read-only and locally: the
//! titles and addresses never leave the process and are not logged, and no
//! permission prompt is involved (these folders are not protected by macOS).
//! Safari and Firefox keep theirs in binary or sqlite files and are not read.
//!
//! A bookmark only ranks candidates for "open X" when nothing is an
//! installed app of that name; it never overrides one. A spoken name resolves
//! when it equals a bookmark title letter for letter (case, punctuation and
//! a leading "the" aside) and exactly one address carries that title. Titles
//! that are long page titles never equal a spoken name, so only the short,
//! named bookmarks the user made by hand ever match. `javascript:` and other
//! non-web addresses are dropped on load.

use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Bookmark titles of the user, keyed by their spoken form.
#[derive(Debug, Clone, Default)]
pub struct Bookmarks {
    by_title: HashMap<String, Vec<String>>,
}

fn key(s: &str) -> String {
    let words: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut w: Vec<&str> = words.iter().map(String::as_str).collect();
    if w.first() == Some(&"the") {
        w.remove(0);
    }
    w.join(" ")
}

fn walk(v: &Value, out: &mut Vec<(String, String)>) {
    match v["type"].as_str() {
        Some("url") => {
            if let (Some(name), Some(url)) = (v["name"].as_str(), v["url"].as_str()) {
                out.push((name.to_string(), url.to_string()));
            }
        }
        _ => {
            if let Some(kids) = v["children"].as_array() {
                for k in kids {
                    walk(k, out);
                }
            }
        }
    }
}

/// (title, address) pairs of a Chrome or Edge `Bookmarks` file's contents.
pub fn parse_bookmarks(json: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(roots) = v["roots"].as_object() {
        for r in roots.values() {
            walk(r, &mut out);
        }
    }
    out
}

/// Chrome and Edge profile `Bookmarks` files of this machine.
fn bookmark_files() -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(h) = std::env::var_os("HOME") {
        let app = Path::new(&h).join("Library/Application Support");
        bases.push(app.join("Google/Chrome"));
        bases.push(app.join("Microsoft Edge"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        let l = Path::new(&l);
        bases.push(l.join(r"Google\Chrome\User Data"));
        bases.push(l.join(r"Microsoft\Edge\User Data"));
    }
    let mut files = Vec::new();
    for b in bases {
        let Ok(rd) = std::fs::read_dir(&b) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "Default" || name.starts_with("Profile ") {
                let f = e.path().join("Bookmarks");
                if f.is_file() {
                    files.push(f);
                }
            }
        }
    }
    files.sort();
    files
}

/// Read the bookmarks of every Chrome and Edge profile found (empty when
/// there are none). Read-only; a file that cannot be read is skipped.
pub fn scan_bookmarks() -> Bookmarks {
    let mut pairs = Vec::new();
    for f in bookmark_files() {
        if let Ok(s) = std::fs::read_to_string(&f) {
            pairs.extend(parse_bookmarks(&s));
        }
    }
    Bookmarks::new(pairs)
}

impl Bookmarks {
    /// Index (title, address) pairs. Only `http` and `https` addresses without
    /// spaces are kept; titles of fewer than 3 letters are ignored.
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut by_title: HashMap<String, Vec<String>> = HashMap::new();
        for (title, url) in pairs {
            let lower = url.to_ascii_lowercase();
            let web = lower.starts_with("https://") || lower.starts_with("http://");
            if !web || url.len() > 500 || url.chars().any(char::is_whitespace) {
                continue;
            }
            let k = key(&title);
            if k.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
                continue;
            }
            let urls = by_title.entry(k).or_default();
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
        Self { by_title }
    }

    /// Number of distinct titles.
    pub fn len(&self) -> usize {
        self.by_title.len()
    }

    /// Whether there are no bookmarks.
    pub fn is_empty(&self) -> bool {
        self.by_title.is_empty()
    }

    /// The address of the one bookmark titled `spoken`, if there is exactly one.
    pub fn find(&self, spoken: &str) -> Option<&str> {
        match self.by_title.get(&key(spoken))?.as_slice() {
            [one] => Some(one.as_str()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bookmarks bar","children":[
        {"type":"url","name":"Jira","url":"https://acme.atlassian.net/jira"},
        {"type":"folder","name":"Work","children":[
            {"type":"url","name":"The Wiki","url":"https://wiki.acme.com/"},
            {"type":"url","name":"Dup","url":"https://a.example/"},
            {"type":"url","name":"Dup","url":"https://b.example/"},
            {"type":"url","name":"Bookmarklet","url":"javascript:alert(1)"},
            {"type":"url","name":"Local","url":"file:///etc/passwd"}]}]},
        "other":{"type":"folder","name":"Other","children":[]}}}"#;

    #[test]
    fn titles_resolve_only_when_unique_and_web() {
        let b = Bookmarks::new(parse_bookmarks(FILE));
        assert_eq!(b.find("jira"), Some("https://acme.atlassian.net/jira"));
        assert_eq!(b.find("wiki"), Some("https://wiki.acme.com/"));
        assert_eq!(b.find("the wiki"), Some("https://wiki.acme.com/"));
        assert_eq!(b.find("dup"), None, "two addresses");
        assert_eq!(b.find("bookmarklet"), None);
        assert_eq!(b.find("local"), None);
        assert_eq!(b.find("jir"), None);
        assert!(parse_bookmarks("not json").is_empty());
    }
}
