//! Spoken web addresses: "youtube dot com", "w w w dot python dot org",
//! "g i t h u b dot com slash openai", "example dot co dot in".
//!
//! `parse` turns the words into a validated `https` URL or returns `None`.
//! Validation uses the Public Suffix List, so only real top level domains and
//! suffixes count. Anything that does not read as one address returns `None`
//! and the caller hands the request on.

use crate::psl;

/// A validated address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenUrl {
    /// Full URL, `https` unless the user said `http`.
    pub url: String,
    /// Host without `www.`.
    pub host: String,
}

/// Top level domains that are far more likely to be file extensions or app
/// bundles than web addresses when somebody says "main dot py".
const FILE_LIKE_TLDS: &[&str] = &[
    "py", "sh", "md", "rs", "pl", "ps", "cs", "so", "mp", "pm", "zip", "mov", "app",
];

const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "and", "at", "for", "from", "in", "into", "of", "on", "or", "then", "to", "with",
    "it", "that", "this", "these", "those", "them", "there", "here", "is", "my", "me", "please",
];

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Dot,
    Slash,
    Colon,
    Dash,
    Underscore,
}

fn tokenize(text: &str) -> Option<Vec<Tok>> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| ",;!?\"'".contains(c))
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        let next = words.get(i + 1).map(String::as_str);
        match (w, next) {
            ("forward", Some("slash")) => {
                out.push(Tok::Slash);
                i += 2;
                continue;
            }
            ("back", Some("slash")) | ("backslash", _) | ("at", Some("sign" | "symbol")) => {
                return None
            }
            _ => {}
        }
        let tok = match w {
            "dot" => Tok::Dot,
            "slash" => Tok::Slash,
            "colon" => Tok::Colon,
            "dash" | "hyphen" => Tok::Dash,
            "underscore" => Tok::Underscore,
            _ => {
                // Literal punctuation inside a word: "youtube.com/watch".
                if w.contains(['.', '/', ':', '-', '_']) && w.len() > 1 {
                    push_literal(w, &mut out)?;
                    i += 1;
                    continue;
                }
                Tok::Word(w.to_string())
            }
        };
        out.push(tok);
        i += 1;
    }
    // Trailing literal full stop of a dictated sentence is not part of the address.
    Some(merge_spelled(out))
}

fn push_literal(w: &str, out: &mut Vec<Tok>) -> Option<()> {
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<Tok>| {
        if !cur.is_empty() {
            out.push(Tok::Word(std::mem::take(cur)));
        }
    };
    for ch in w.chars() {
        let t = match ch {
            '.' => Tok::Dot,
            '/' => Tok::Slash,
            ':' => Tok::Colon,
            '-' => Tok::Dash,
            '_' => Tok::Underscore,
            c if c.is_ascii_alphanumeric() => {
                cur.push(c);
                continue;
            }
            _ => return None,
        };
        flush(&mut cur, out);
        out.push(t);
    }
    flush(&mut cur, out);
    // A dictated sentence ends with a full stop: "open amazon.com."
    if out.last() == Some(&Tok::Dot) {
        out.pop();
    }
    Some(())
}

/// Merge runs of single letters or digits into one word: "g i t h u b" gives "github".
fn merge_spelled(toks: Vec<Tok>) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut Vec<Tok>| {
        if !run.is_empty() {
            out.push(Tok::Word(std::mem::take(run)));
        }
    };
    for t in toks {
        match &t {
            Tok::Word(w) if w.len() == 1 && w.chars().all(|c| c.is_ascii_alphanumeric()) => {
                run.push_str(w);
            }
            _ => {
                flush(&mut run, &mut out);
                out.push(t);
            }
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Parse `text` as one spoken or written web address.
pub fn parse(text: &str) -> Option<SpokenUrl> {
    let toks = tokenize(text)?;
    if !toks.contains(&Tok::Dot) {
        return None;
    }
    let mut i = 0;
    let mut scheme = "https";
    if let (Some(Tok::Word(s)), Some(Tok::Colon), Some(Tok::Slash), Some(Tok::Slash)) =
        (toks.first(), toks.get(1), toks.get(2), toks.get(3))
    {
        match s.as_str() {
            "http" => scheme = "http",
            "https" => {}
            _ => return None,
        }
        i = 4;
    }
    // Host: words and dots (and dashes) up to the first slash.
    let end = toks[i..]
        .iter()
        .position(|t| *t == Tok::Slash)
        .map_or(toks.len(), |p| p + i);
    let host_toks = &toks[i..end];
    let host = build_host(host_toks)?;
    let path = build_path(&toks[end..])?;
    Some(SpokenUrl {
        url: format!("{scheme}://{host}{path}"),
        host,
    })
}

fn build_host(toks: &[Tok]) -> Option<String> {
    // labels separated by Dot; within a label words are squashed, dashes kept.
    let mut labels: Vec<String> = vec![String::new()];
    let mut words_in_label = 0;
    for t in toks {
        match t {
            Tok::Dot => {
                labels.push(String::new());
                words_in_label = 0;
            }
            Tok::Dash => labels.last_mut()?.push('-'),
            Tok::Underscore | Tok::Colon | Tok::Slash => return None,
            Tok::Word(w) => {
                if FUNCTION_WORDS.contains(&w.as_str()) && !labels.last()?.is_empty() {
                    return None;
                }
                if labels.last()?.is_empty() && labels.len() == 1 && w == "the" {
                    continue; // "open the youtube dot com"
                }
                words_in_label += 1;
                if words_in_label > 3 || !w.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return None;
                }
                labels.last_mut()?.push_str(w);
            }
        }
    }
    if labels.first().is_some_and(|l| l == "www") && labels.len() > 2 {
        labels.remove(0);
    }
    let host = labels.join(".");
    let tld = labels.last()?.as_str();
    if FILE_LIKE_TLDS.contains(&tld) {
        return None;
    }
    psl::registrable(&host)?;
    Some(host)
}

fn build_path(toks: &[Tok]) -> Option<String> {
    let mut path = String::new();
    let mut seg = String::new();
    let mut words = 0;
    for t in toks {
        match t {
            Tok::Slash => {
                if !seg.is_empty() {
                    path.push('/');
                    path.push_str(&seg);
                    seg.clear();
                    words = 0;
                }
            }
            Tok::Word(w) => {
                words += 1;
                if words > 1 && !seg.ends_with(['-', '_', '.'])
                    || !w.chars().all(|c| c.is_ascii_alphanumeric())
                {
                    return None;
                }
                seg.push_str(w);
            }
            Tok::Dash => seg.push('-'),
            Tok::Underscore => seg.push('_'),
            Tok::Dot => seg.push('.'),
            Tok::Colon => return None,
        }
    }
    if !seg.is_empty() {
        path.push('/');
        path.push_str(&seg);
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Option<String> {
        parse(s).map(|x| x.url)
    }

    #[test]
    fn spoken_dots() {
        assert_eq!(u("youtube dot com").as_deref(), Some("https://youtube.com"));
        assert_eq!(u("python dot org").as_deref(), Some("https://python.org"));
        assert_eq!(
            u("example dot co dot in").as_deref(),
            Some("https://example.co.in")
        );
        assert_eq!(u("msrit dot edu").as_deref(), Some("https://msrit.edu"));
        assert_eq!(
            u("hugging face dot co").as_deref(),
            Some("https://huggingface.co")
        );
        assert_eq!(
            u("the youtube dot com").as_deref(),
            Some("https://youtube.com")
        );
    }

    #[test]
    fn spelled_and_www() {
        assert_eq!(
            u("w w w dot google dot com").as_deref(),
            Some("https://google.com")
        );
        assert_eq!(
            u("g i t h u b dot com").as_deref(),
            Some("https://github.com")
        );
        assert_eq!(
            u("web dash site dot com").as_deref(),
            Some("https://web-site.com")
        );
    }

    #[test]
    fn schemes_and_paths() {
        assert_eq!(
            u("https colon slash slash github dot com slash openai").as_deref(),
            Some("https://github.com/openai")
        );
        assert_eq!(
            u("github dot com slash openai slash codex").as_deref(),
            Some("https://github.com/openai/codex")
        );
        assert_eq!(
            u("http colon slash slash example dot com").as_deref(),
            Some("http://example.com")
        );
        assert_eq!(
            u("wiki dot org slash a underscore b").as_deref(),
            Some("https://wiki.org/a_b")
        );
    }

    #[test]
    fn literal_addresses() {
        assert_eq!(u("youtube.com").as_deref(), Some("https://youtube.com"));
        assert_eq!(u("Amazon.com.").as_deref(), Some("https://amazon.com"));
        assert_eq!(
            u("example.com/docs").as_deref(),
            Some("https://example.com/docs")
        );
    }

    #[test]
    fn rejects_things_that_are_not_addresses() {
        for s in [
            "youtube",
            "the door",
            "main dot py",
            "notes.app",
            "report.pdf",
            "door dot zzzz",
            "mail at gmail dot com",
            "the door dot com is open",
            "co dot in",
            "dot com",
            "flip kart dot com and then something",
        ] {
            assert_eq!(u(s), None, "{s}");
        }
    }
}
