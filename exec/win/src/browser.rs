//! Browser knowledge that needs no Windows API: names, executables, URL
//! normalisation, and tab selection by index or text.

use crate::fuzzy;

#[derive(Debug)]
pub struct Browser {
    pub canonical: &'static str,
    pub names: &'static [&'static str],
    /// lowercase exe stem of the main process
    pub stem: &'static str,
    pub exe: &'static str,
}

pub const BROWSERS: &[Browser] = &[
    Browser { canonical: "Google Chrome", names: &["chrome", "google chrome", "crome"], stem: "chrome", exe: "chrome.exe" },
    Browser { canonical: "Microsoft Edge", names: &["edge", "microsoft edge", "msedge"], stem: "msedge", exe: "msedge.exe" },
    Browser { canonical: "Brave", names: &["brave", "brave browser"], stem: "brave", exe: "brave.exe" },
    Browser { canonical: "Firefox", names: &["firefox", "mozilla firefox", "fire fox"], stem: "firefox", exe: "firefox.exe" },
    Browser { canonical: "Comet", names: &["comet", "perplexity comet"], stem: "comet", exe: "comet.exe" },
    Browser { canonical: "Opera", names: &["opera"], stem: "opera", exe: "opera.exe" },
    Browser { canonical: "Vivaldi", names: &["vivaldi"], stem: "vivaldi", exe: "vivaldi.exe" },
];

pub fn lookup(spoken: &str) -> Option<&'static Browser> {
    let q = fuzzy::normalize(spoken);
    BROWSERS
        .iter()
        .find(|b| b.names.iter().any(|n| fuzzy::normalize(n) == q))
        .or_else(|| {
            let mut best: Option<(&Browser, f64)> = None;
            for b in BROWSERS {
                let s = b.names.iter().map(|n| fuzzy::score(spoken, n)).fold(0.0, f64::max);
                if s >= fuzzy::ACCEPT && best.map(|x| s > x.1).unwrap_or(true) {
                    best = Some((b, s));
                }
            }
            best.map(|x| x.0)
        })
}

pub fn by_stem(stem: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| b.stem == stem)
}

/// Make something the user said into a URL the browser can open.
/// `github.com` becomes `https://github.com`; text without a dot (and not
/// localhost or an IP) is rejected so it is not sent to a search engine by
/// accident.
pub fn normalize_url(input: &str) -> Result<String, String> {
    let u = input.trim();
    if u.is_empty() {
        return Err("empty URL".into());
    }
    if u.chars().any(|c| c.is_whitespace()) {
        return Err(format!("'{u}' contains spaces and is not a URL"));
    }
    if let Some(pos) = u.find("://") {
        let scheme = &u[..pos];
        if scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') && !scheme.is_empty() {
            return match scheme.to_ascii_lowercase().as_str() {
                "http" | "https" | "file" | "ftp" | "chrome" | "edge" | "brave" | "about" => Ok(u.to_string()),
                _ => Err(format!("refusing to open a {scheme}: link in the browser")),
            };
        }
    }
    if u.starts_with("about:") {
        return Ok(u.to_string());
    }
    let host = u.split(['/', '?', '#']).next().unwrap_or(u);
    let host_only = host.rsplit('@').next().unwrap_or(host);
    let name = host_only.split(':').next().unwrap_or(host_only);
    let looks_host = name.contains('.') || name.eq_ignore_ascii_case("localhost");
    if !looks_host {
        return Err(format!("'{u}' does not look like a web address"));
    }
    Ok(format!("https://{u}"))
}

/// Strip the decorations browsers add to a tab's accessible name, such as
/// Edge and Chrome's " - Memory usage - 21.7 MB".
pub fn clean_title(name: &str) -> String {
    let mut t = name.trim();
    if let Some(p) = t.find(" - Memory usage - ") {
        t = &t[..p];
    }
    for suffix in [", Audio playing", ", Muted", ", Camera recording", ", Microphone recording", ", Sharing your screen"] {
        if let Some(p) = t.find(suffix) {
            t = &t[..p];
        }
    }
    t.trim().to_string()
}

/// Map a 1-based (or negative, from the end) index to a 0-based position.
pub fn resolve_index(index: i64, len: usize) -> Option<usize> {
    let n = len as i64;
    let i = match index {
        0 => return None,
        i if i > 0 => i - 1,
        i => n + i,
    };
    if (0..n).contains(&i) {
        Some(i as usize)
    } else {
        None
    }
}

/// Position one step after (`next`) or before (`previous`) the active tab,
/// wrapping at the ends. With no known active tab, `next` is the first tab
/// and `previous` the last. None for an empty window or another direction.
pub fn relative_index(active: Option<usize>, len: usize, direction: &str) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match (direction, active) {
        ("next", Some(a)) => Some((a + 1) % len),
        ("previous", Some(a)) => Some((a + len - 1) % len),
        ("next", None) => Some(0),
        ("previous", None) => Some(len - 1),
        _ => None,
    }
}

/// Positions of tabs whose title or URL matches `text`: substring match first,
/// fuzzy as a fallback.
/// Most tabs one `browser_tab_close` call may close by text match (same limit as the macOS executor).
pub const MAX_TABS_PER_CLOSE: usize = 5;

pub fn match_tabs(titles: &[String], urls: &[Option<String>], text: &str) -> Vec<usize> {
    let t = fuzzy::normalize(text);
    let contains: Vec<usize> = (0..titles.len())
        .filter(|&i| {
            fuzzy::normalize(&titles[i]).contains(&t)
                || urls.get(i).and_then(|u| u.as_ref()).map(|u| u.to_lowercase().contains(&text.to_lowercase())).unwrap_or(false)
        })
        .collect();
    if !contains.is_empty() {
        return contains;
    }
    let mut scored: Vec<(usize, f64)> = (0..titles.len())
        .map(|i| (i, fuzzy::score(text, &titles[i])))
        .filter(|(_, s)| *s >= fuzzy::ACCEPT)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|x| x.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_lookup() {
        assert_eq!(lookup("Chrome").unwrap().stem, "chrome");
        assert_eq!(lookup("microsoft edge").unwrap().stem, "msedge");
        assert_eq!(lookup("crome").unwrap().stem, "chrome");
        assert!(lookup("notepad").is_none());
        assert_eq!(by_stem("brave").unwrap().canonical, "Brave");
    }

    #[test]
    fn urls() {
        assert_eq!(normalize_url("github.com").unwrap(), "https://github.com");
        assert_eq!(normalize_url("https://a.b/c?d=1").unwrap(), "https://a.b/c?d=1");
        assert_eq!(normalize_url("localhost:3000/x").unwrap(), "https://localhost:3000/x");
        assert_eq!(normalize_url("about:blank").unwrap(), "about:blank");
        assert!(normalize_url("javascript://x%0aalert(1)").is_err());
        assert!(normalize_url("ms-settings://x").is_err());
        assert!(normalize_url("weather today").is_err());
        assert!(normalize_url("weather").is_err());
        assert!(normalize_url("").is_err());
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("Example Domain - Memory usage - 21.7 MB"), "Example Domain");
        assert_eq!(clean_title("Lo-fi mix, Audio playing"), "Lo-fi mix");
        assert_eq!(clean_title("Plain"), "Plain");
    }

    #[test]
    fn indexes() {
        assert_eq!(resolve_index(1, 3), Some(0));
        assert_eq!(resolve_index(3, 3), Some(2));
        assert_eq!(resolve_index(4, 3), None);
        assert_eq!(resolve_index(-1, 3), Some(2));
        assert_eq!(resolve_index(-3, 3), Some(0));
        assert_eq!(resolve_index(-4, 3), None);
        assert_eq!(resolve_index(0, 3), None);
    }

    #[test]
    fn relative_moves_wrap() {
        assert_eq!(relative_index(Some(1), 4, "next"), Some(2));
        assert_eq!(relative_index(Some(3), 4, "next"), Some(0));
        assert_eq!(relative_index(Some(1), 4, "previous"), Some(0));
        assert_eq!(relative_index(Some(0), 4, "previous"), Some(3));
        assert_eq!(relative_index(Some(0), 1, "next"), Some(0));
        assert_eq!(relative_index(None, 3, "next"), Some(0));
        assert_eq!(relative_index(None, 3, "previous"), Some(2));
        assert_eq!(relative_index(Some(0), 0, "next"), None);
        assert_eq!(relative_index(Some(0), 3, "sideways"), None);
    }

    #[test]
    fn tab_matching() {
        let titles: Vec<String> = ["Inbox - Gmail", "GitHub", "YouTube - Lo-fi", "Docs"].iter().map(|s| s.to_string()).collect();
        let urls = vec![None, Some("https://github.com/x".to_string()), None, None];
        assert_eq!(match_tabs(&titles, &urls, "gmail"), vec![0]);
        assert_eq!(match_tabs(&titles, &urls, "github.com"), vec![1]);
        assert_eq!(match_tabs(&titles, &urls, "youtub"), vec![2]);
        assert_eq!(match_tabs(&titles, &urls, "yotube"), vec![2]);
        assert!(match_tabs(&titles, &urls, "zzzz").is_empty());
    }

    #[test]
    fn close_limit_matches_the_mac_executor() {
        assert_eq!(MAX_TABS_PER_CLOSE, 5);
    }
}
