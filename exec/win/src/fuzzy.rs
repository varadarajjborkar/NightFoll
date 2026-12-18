//! Fuzzy name matching for spoken application, device and window names.
//!
//! Speech-to-text turns "Visual Studio Code" into "vs code", "WhatsApp" into
//! "what's app" and "Chrome" into "crome". The score combines exact and
//! compact equality, prefix and token matches, and Jaro-Winkler similarity,
//! so the right candidate wins without guessing between near ties.

pub const ACCEPT: f64 = 0.84;
const AMBIGUITY_GAP: f64 = 0.03;

const NOISE: [&str; 9] = [
    "the", "app", "application", "microsoft", "windows", "program", "please", "my", "a",
];

/// Lowercase, fold punctuation to single spaces, drop apostrophes.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for ch in s.chars() {
        let c = ch.to_ascii_lowercase();
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn strip_noise(s: &str) -> String {
    let kept: Vec<&str> = s.split(' ').filter(|t| !NOISE.contains(t)).collect();
    if kept.is_empty() {
        s.to_string()
    } else {
        kept.join(" ")
    }
}

pub fn jaro(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let dist = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut a_match = vec![false; a.len()];
    let mut b_match = vec![false; b.len()];
    let mut matches = 0usize;
    for i in 0..a.len() {
        let lo = i.saturating_sub(dist);
        let hi = (i + dist + 1).min(b.len());
        for j in lo..hi {
            if !b_match[j] && a[i] == b[j] {
                a_match[i] = true;
                b_match[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..a.len() {
        if a_match[i] {
            while !b_match[k] {
                k += 1;
            }
            if a[i] != b[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }
    let m = matches as f64;
    (m / a.len() as f64 + m / b.len() as f64 + (m - transpositions as f64 / 2.0) / m) / 3.0
}

pub fn jaro_winkler(a: &str, b: &str) -> f64 {
    let j = jaro(a, b);
    let prefix = a
        .chars()
        .zip(b.chars())
        .take(4)
        .take_while(|(x, y)| x == y)
        .count() as f64;
    j + prefix * 0.1 * (1.0 - j)
}

fn pair_score(q: &str, c: &str) -> f64 {
    if q.is_empty() || c.is_empty() {
        return 0.0;
    }
    if q == c {
        return 1.0;
    }
    let (qc, cc) = (compact(q), compact(c));
    if qc == cc {
        return 0.99;
    }
    // every query token is a prefix of a distinct candidate token
    let qt: Vec<&str> = q.split(' ').collect();
    let ct: Vec<&str> = c.split(' ').collect();
    if qt.iter().all(|t| ct.iter().any(|u| u.starts_with(t))) {
        let ratio = qt.len() as f64 / ct.len() as f64;
        return 0.90 + 0.08 * ratio.min(1.0);
    }
    if cc.starts_with(&qc) && qc.len() >= 3 {
        return 0.90 + 0.05 * (qc.len() as f64 / cc.len() as f64);
    }
    // candidate tokens all appear in the query ("open google chrome please")
    if ct.iter().all(|u| qt.contains(u)) && ct.len() >= 1 && cc.len() >= 3 {
        return 0.93;
    }
    if cc.contains(&qc) && qc.len() >= 4 {
        return 0.80 + 0.08 * (qc.len() as f64 / cc.len() as f64);
    }
    let whole = jaro_winkler(&qc, &cc);
    // token-wise: average of the best match for each query token
    let mut sum = 0.0;
    for t in &qt {
        let best = ct
            .iter()
            .map(|u| {
                let r = t.len().min(u.len()) as f64 / t.len().max(u.len()).max(1) as f64;
                jaro_winkler(t, u) * (0.8 + 0.2 * r)
            })
            .fold(0.0, f64::max);
        sum += best;
    }
    let tokenwise = sum / qt.len() as f64;
    // the wider the length gap the less we trust a pure edit-distance match
    let len_ratio = qc.len().min(cc.len()) as f64 / qc.len().max(cc.len()) as f64;
    (whole * (0.75 + 0.25 * len_ratio)).max(tokenwise * 0.97)
}

/// Similarity in 0..=1 between a spoken query and a candidate name.
pub fn score(query: &str, candidate: &str) -> f64 {
    let q = normalize(query);
    let c = normalize(candidate);
    let direct = pair_score(&q, &c);
    let qs = strip_noise(&q);
    let cs = strip_noise(&c);
    if qs != q || cs != c {
        direct.max(pair_score(&qs, &cs) * 0.99)
    } else {
        direct
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    One { index: usize, score: f64 },
    Ambiguous(Vec<(usize, f64)>),
    None,
}

/// Choose the best of `candidates` for `query`. A near tie between two
/// different names is reported as ambiguous instead of guessing.
pub fn pick<S: AsRef<str>>(query: &str, candidates: &[S]) -> Pick {
    let mut scored: Vec<(usize, f64)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (i, score(query, c.as_ref())))
        .filter(|(_, s)| *s >= ACCEPT)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    match scored.len() {
        0 => Pick::None,
        1 => Pick::One {
            index: scored[0].0,
            score: scored[0].1,
        },
        _ => {
            let top = scored[0].1;
            let near: Vec<(usize, f64)> = scored
                .iter()
                .copied()
                .filter(|(_, s)| top - *s < AMBIGUITY_GAP)
                .collect();
            let distinct = near
                .iter()
                .map(|(i, _)| normalize(candidates[*i].as_ref()))
                .collect::<std::collections::BTreeSet<_>>();
            if top < 0.985 && distinct.len() > 1 {
                Pick::Ambiguous(near)
            } else {
                Pick::One {
                    index: scored[0].0,
                    score: top,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_folds_punctuation() {
        assert_eq!(normalize("What's  App!"), "whats app");
        assert_eq!(normalize("  Visual-Studio_Code "), "visual studio code");
    }

    #[test]
    fn exact_and_compact() {
        assert_eq!(score("Chrome", "chrome"), 1.0);
        assert!(score("what's app", "WhatsApp") >= 0.99);
        assert!(score("file explorer", "File Explorer") == 1.0);
    }

    #[test]
    fn typos_and_prefixes() {
        assert!(score("crome", "Google Chrome") >= ACCEPT, "{}", score("crome", "Google Chrome"));
        assert!(score("spotfy", "Spotify") >= ACCEPT);
        assert!(score("note", "Notepad") >= ACCEPT);
        assert!(score("power", "PowerShell") >= ACCEPT);
        assert!(score("terminal", "Windows Terminal") >= 0.95);
    }

    #[test]
    fn unrelated_names_do_not_match() {
        assert!(score("spotify", "Notepad") < ACCEPT);
        assert!(score("calculator", "Camera") < ACCEPT);
        assert!(score("settings", "Sticky Notes") < ACCEPT);
        assert!(score("word", "Wordpad") < 0.99);
    }

    #[test]
    fn pick_prefers_exact_over_prefix() {
        let c = ["Notepad", "Notepad++", "OneNote"];
        assert_eq!(pick("notepad", &c), Pick::One { index: 0, score: 1.0 });
    }

    #[test]
    fn pick_reports_ambiguity() {
        let c = ["Google Chrome", "Google Chrome Canary"];
        match pick("google", &c) {
            Pick::Ambiguous(v) => assert_eq!(v.len(), 2),
            other => panic!("expected ambiguous, got {other:?}"),
        }
    }

    #[test]
    fn pick_none_when_nothing_close() {
        assert_eq!(pick("zzzzzz", &["Notepad", "Paint"]), Pick::None);
    }

    #[test]
    fn jaro_winkler_reference_values() {
        assert!((jaro_winkler("martha", "marhta") - 0.9611).abs() < 0.001);
        assert!((jaro_winkler("dixon", "dicksonx") - 0.8133).abs() < 0.001);
        assert_eq!(jaro_winkler("abc", "abc"), 1.0);
    }
}
