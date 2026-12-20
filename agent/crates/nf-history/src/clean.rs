//! What may be stored: cleaning of titles, URLs and requests, entity names and the app denylist.
//!
//! Nothing here sees pixels or typed text. Window titles are clipped, URLs lose their query and
//! fragment (and opaque path segments), and a request that mentions a secret is stored as
//! `[hidden]`.

use nf_context::mentions_secret;

/// Longest stored window title, in characters.
pub const TITLE_MAX: usize = 80;
/// Longest stored URL path, in characters.
pub const PATH_MAX: usize = 80;
/// Longest stored request, in characters.
pub const REQUEST_MAX: usize = 160;

/// What replaces a request that mentions a secret.
pub const HIDDEN: &str = "[hidden]";

/// File extensions that make a word a document name.
const DOC_EXTS: &[&str] = &[
    "pdf",
    "doc",
    "docx",
    "xls",
    "xlsx",
    "csv",
    "ppt",
    "pptx",
    "key",
    "numbers",
    "pages",
    "txt",
    "md",
    "rtf",
    "odt",
    "ods",
    "odp",
    "tex",
    "ipynb",
    "py",
    "rs",
    "swift",
    "js",
    "ts",
    "json",
    "zip",
    "png",
    "jpg",
    "jpeg",
    "mov",
    "mp4",
    "mp3",
    "psd",
    "fig",
    "sketch",
    "xcodeproj",
];

/// Words that carry no topic.
const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "to", "in", "on", "at", "for", "with", "from", "by", "is",
    "it", "my", "me", "i", "we", "you", "this", "that", "these", "those", "was", "were", "be",
    "am", "are", "do", "did", "does", "please", "can", "could", "would", "will", "just", "then",
    "so", "up", "out", "as", "its", "not", "no", "yes", "ok", "okay", "what", "which", "who",
    "your", "our", "his", "her", "their", "there", "here", "about", "into", "over", "now",
];

/// Collapse whitespace, drop control characters and clip to `n` characters.
pub fn clip(s: &str, n: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n {
        flat
    } else {
        let mut t: String = flat.chars().take(n.saturating_sub(3)).collect();
        t.push_str("...");
        t
    }
}

/// A window title as stored.
pub fn clean_title(s: &str) -> String {
    clip(s, TITLE_MAX)
}

/// A request as stored: secrets become `[hidden]`.
pub fn clean_request(s: &str) -> String {
    if mentions_secret(s) {
        HIDDEN.to_string()
    } else {
        clip(s, REQUEST_MAX)
    }
}

/// Host and path of a URL; query, fragment, user info and port are dropped. Opaque path
/// segments (long hex or base64 tokens, as in share links) are dropped too. `None` when the text
/// has no host.
pub fn split_url(url: &str, keep_path: bool) -> Option<(String, String)> {
    let u = url.trim();
    let rest = u.split_once("://").map_or(u, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("").to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.is_empty() || !host.contains('.') && host != "localhost" {
        return None;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    let path = if keep_path {
        let segs: Vec<&str> = path
            .split('/')
            .filter(|s| !s.is_empty() && !opaque(s))
            .collect();
        let p = segs.join("/");
        clip(&p, PATH_MAX)
    } else {
        String::new()
    };
    Some((host, path))
}

fn opaque(seg: &str) -> bool {
    seg.chars().count() >= 24
        && seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '=')
        && seg.chars().any(|c| c.is_ascii_digit())
}

/// Lowercase app name without a vendor prefix or a launcher suffix, so "Google Chrome", "Chrome"
/// and "chrome.exe" are one entity.
pub fn canon_app(name: &str) -> String {
    let mut n = name.trim().to_lowercase();
    for suf in [".app", ".exe"] {
        if let Some(s) = n.strip_suffix(suf) {
            n = s.to_string();
        }
    }
    for pre in ["google ", "microsoft "] {
        if let Some(s) = n.strip_prefix(pre) {
            n = s.to_string();
        }
    }
    n
}

/// Whether the app (or the title, for private windows) must never be recorded.
pub fn is_denied(app: &str, title: &str, deny_apps: &[String]) -> bool {
    let a = app.to_lowercase();
    if deny_apps
        .iter()
        .any(|d| !d.is_empty() && a.contains(&d.to_lowercase()))
    {
        return true;
    }
    let t = title.to_lowercase();
    [
        "private browsing",
        "incognito",
        "inprivate",
        "private window",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// File names (a word with a known extension) found in `text`.
pub fn doc_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| c.is_whitespace() || "()[]{}\"',;:|<>".contains(c)) {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        if let Some((stem, ext)) = w.rsplit_once('.') {
            let ext = ext.to_lowercase();
            if !stem.is_empty() && DOC_EXTS.contains(&ext.as_str()) {
                let n = format!("{}.{ext}", stem.to_lowercase());
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// Base name of a file path, either separator.
pub fn base_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// Topic words of a text: lowercase, no stop words, at least 3 characters (or a digit-bearing
/// token), without duplicates, in order.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
    {
        let w = w.trim_matches('\'');
        if w.is_empty() || STOP.contains(&w) {
            continue;
        }
        if w.chars().count() < 3 && !w.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        if !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// Whether `s` looks like a web address or a file name, that is, a fully specified target.
pub fn names_target(text: &str) -> bool {
    if !doc_names(text).is_empty() {
        return true;
    }
    text.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        if w.starts_with("http") || w.contains("://") {
            return true;
        }
        match w.rsplit_once('.') {
            Some((host, tld)) => {
                !host.is_empty()
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
                    && matches!(
                        tld.to_lowercase().as_str(),
                        "com"
                            | "org"
                            | "net"
                            | "io"
                            | "edu"
                            | "gov"
                            | "co"
                            | "ai"
                            | "dev"
                            | "app"
                            | "in"
                            | "uk"
                            | "de"
                            | "fr"
                            | "me"
                            | "tv"
                            | "ly"
                    )
            }
            None => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_query_fragment_port_and_opaque_segments() {
        assert_eq!(
            split_url("https://www.arXiv.org:443/abs/2309.06180?utm=1#top", true),
            Some(("arxiv.org".into(), "abs/2309.06180".into()))
        );
        assert_eq!(
            split_url(
                "https://u:p@example.com/share/Ab3dE5gH7jK9mN2pQ4sT6vX8z0/x",
                true
            ),
            Some(("example.com".into(), "share/x".into()))
        );
        assert_eq!(
            split_url("https://example.com/a/b", false),
            Some(("example.com".into(), String::new()))
        );
        assert_eq!(split_url("not a url", true), None);
        assert_eq!(split_url("file:///Users/me/a.pdf", true), None);
    }

    #[test]
    fn secrets_are_hidden_and_titles_clipped() {
        assert_eq!(clean_request("my password is hunter2"), HIDDEN);
        assert_eq!(clean_request("open  Notes"), "open Notes");
        let long = "x".repeat(300);
        assert_eq!(clean_title(&long).chars().count(), TITLE_MAX);
        assert_eq!(clean_title("a\tb\nc"), "a b c");
    }

    #[test]
    fn app_names_are_canonical_and_the_denylist_matches() {
        assert_eq!(canon_app("Google Chrome"), "chrome");
        assert_eq!(canon_app("chrome.exe"), "chrome");
        assert_eq!(canon_app("Microsoft Word"), "word");
        let deny = vec!["1Password".to_string()];
        assert!(is_denied("1Password 7", "Vault", &deny));
        assert!(is_denied("Safari", "News - Private Browsing", &deny));
        assert!(!is_denied("Safari", "News", &deny));
    }

    #[test]
    fn documents_and_targets_are_found() {
        assert_eq!(
            doc_names("Lease.PDF (page 3 of 10) - Preview"),
            vec!["lease.pdf"]
        );
        assert_eq!(doc_names("budget.xlsx - Excel"), vec!["budget.xlsx"]);
        assert!(names_target("open apple.com"));
        assert!(names_target("open budget.xlsx"));
        assert!(!names_target("open the paper"));
        assert!(!names_target("I ate an apple"));
        assert_eq!(base_name("C:\\Users\\a\\lease.pdf"), "lease.pdf");
        assert_eq!(base_name("/Users/a/lease.pdf"), "lease.pdf");
    }

    #[test]
    fn tokens_drop_stop_words() {
        assert_eq!(
            tokens("Open the KV cache paper"),
            vec!["open", "cache", "paper"]
        );
    }
}
