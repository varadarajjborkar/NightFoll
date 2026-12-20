//! Rank candidates against the request and decide what to ask.

use super::detect::OpenEnded;
use super::{Candidate, Kind};
use nf_fuzzy::{similarity, words};

/// Below this the best candidate is not the thing asked for: stop on the results.
pub const NO_MATCH: f64 = 0.45;
/// At or above this a candidate may be a clear winner.
pub const CLEAR: f64 = 0.75;
/// How far ahead of the runner-up a clear winner must be.
pub const MARGIN: f64 = 0.15;

/// A candidate with its score.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The candidate.
    pub cand: Candidate,
    /// 0 to about 1.2.
    pub score: f64,
}

/// What to do with the ranked list.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// One clear winner: ask a single yes or no.
    Winner(Candidate),
    /// No clear winner: read the best (up to three).
    Top(Vec<Candidate>),
    /// Nothing matches: stay on the results and hand back.
    NoMatch,
}

fn weight(w: &str) -> f64 {
    let digits = w.chars().any(|c| c.is_ascii_digit());
    1.0 + (w.chars().count().min(8) as f64) / 8.0 + if digits { 0.5 } else { 0.0 }
}

fn word_matches(q: &str, t: &str) -> bool {
    if q == t {
        return true;
    }
    let (ql, tl) = (q.chars().count(), t.chars().count());
    if ql >= 4 && tl >= 4 && (t.starts_with(q) || q.starts_with(t)) {
        return true;
    }
    ql >= 5 && tl >= 5 && similarity(q, t) >= 0.8
}

/// Share of the query's words found among `hay`, weighted.
fn coverage(query: &[String], hay: &[String]) -> (f64, Vec<usize>) {
    let total: f64 = query.iter().map(|w| weight(w)).sum();
    if total == 0.0 {
        return (0.0, vec![]);
    }
    let mut got = 0.0;
    let mut at = Vec::new();
    for q in query {
        if let Some(p) = hay.iter().position(|t| word_matches(q, t)) {
            got += weight(q);
            at.push(p);
        }
    }
    (got / total, at)
}

/// Score one candidate.
pub fn score(c: &Candidate, oe: &OpenEnded) -> f64 {
    let q = &oe.must;
    let mut s = if q.is_empty() {
        0.5
    } else {
        let title = words(&c.title);
        let other = words(&format!("{} {}", c.source, c.extra));
        let (in_title, order) = coverage(q, &title);
        let mut combined = title.clone();
        combined.extend(other);
        let (in_all, _) = coverage(q, &combined);
        // Words found only in the source or preview count less than words in the title.
        let mut s = in_title + (in_all - in_title).max(0.0) * 0.6;
        if order.windows(2).all(|w| w[0] <= w[1]) && order.len() >= 2 {
            s += 0.05;
        }
        s
    };
    if let Some(ext) = &oe.hints.ext {
        if c.kind == Kind::File || c.kind == Kind::Photo {
            if c.title.to_lowercase().ends_with(&format!(".{ext}")) {
                s += 0.15;
            } else {
                s -= 0.5;
            }
        }
    }
    if let (Some(max), Some(age)) = (oe.hints.max_age_days, c.age_days) {
        s += if age <= max { 0.15 } else { -0.3 };
    }
    s + 0.02 / (1.0 + c.position as f64)
}

/// Candidates sorted best first (page order breaks ties).
pub fn rank(cands: &[Candidate], oe: &OpenEnded) -> Vec<Scored> {
    let mut v: Vec<Scored> = cands
        .iter()
        .map(|c| Scored {
            cand: c.clone(),
            score: score(c, oe),
        })
        .collect();
    v.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cand.position.cmp(&b.cand.position))
    });
    v
}

/// Decide from a ranked list.
pub fn decide(ranked: &[Scored], oe: &OpenEnded) -> Decision {
    let Some(best) = ranked.first() else {
        return Decision::NoMatch;
    };
    if best.score < NO_MATCH {
        return Decision::NoMatch;
    }
    // "The cheapest" or "the best" cannot be read off a title: never a one-yes winner.
    let unverifiable = oe.hints.superlative.is_some() && oe.kind == Some(Kind::Product);
    let runner = ranked.get(1).map_or(0.0, |r| r.score);
    if !unverifiable && best.score >= CLEAR && best.score - runner >= MARGIN {
        return Decision::Winner(best.cand.clone());
    }
    Decision::Top(
        ranked
            .iter()
            .filter(|r| r.score >= NO_MATCH - 0.15)
            .take(3)
            .map(|r| r.cand.clone())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::detect::detect;
    use crate::search::Open;

    fn cand(title: &str, source: &str, pos: usize) -> Candidate {
        Candidate {
            title: title.into(),
            source: source.into(),
            kind: Kind::Video,
            open: Open::Click(format!("e{pos}")),
            position: pos,
            extra: String::new(),
            age_days: None,
        }
    }

    fn oe(t: &str) -> OpenEnded {
        detect(t, &["youtube"], &|_| false).unwrap()
    }

    #[test]
    fn a_title_that_covers_the_query_wins_clearly() {
        let o = oe("open the video of Speed reaching 1 million subscribers");
        let r = rank(
            &[
                cand("Top 10 football skills", "Goals", 0),
                cand("Speed reaching 1 million subscribers", "Speed", 1),
                cand("Speed reacts to subscribers", "Clips", 2),
            ],
            &o,
        );
        assert_eq!(r[0].cand.position, 1);
        assert!(matches!(decide(&r, &o), Decision::Winner(c) if c.position == 1));
    }

    #[test]
    fn two_close_candidates_are_read_out() {
        let o = oe("open the video of rain sounds for sleeping");
        let r = rank(
            &[
                cand("Rain sounds for sleeping 10 hours", "A", 0),
                cand("Rain sounds for sleeping deep", "B", 1),
            ],
            &o,
        );
        assert!(matches!(decide(&r, &o), Decision::Top(v) if v.len() == 2));
    }

    #[test]
    fn nothing_close_is_no_match() {
        let o = oe("open the video of Speed reaching 1 million subscribers");
        let r = rank(
            &[
                cand("Cooking pasta at home", "Chef", 0),
                cand("Guitar lesson one", "Music", 1),
            ],
            &o,
        );
        assert_eq!(decide(&r, &o), Decision::NoMatch);
        assert_eq!(decide(&[], &o), Decision::NoMatch);
    }

    #[test]
    fn the_cheapest_is_never_a_one_yes_winner() {
        let o = detect("find the cheapest charger", &["amazon"], &|_| false).unwrap();
        let c = Candidate {
            kind: Kind::Product,
            ..cand("Anker charger 20W", "Anker", 0)
        };
        let r = rank(&[c], &o);
        assert!(matches!(decide(&r, &o), Decision::Top(_)));
    }

    #[test]
    fn a_small_speech_slip_still_matches() {
        let o = oe("open the video of Speed reaching 1 million subscribers");
        let r = rank(
            &[
                cand("Speed reaches 1 million subscribers", "Speed", 0),
                cand("Other thing entirely different", "X", 1),
            ],
            &o,
        );
        assert!(r[0].score > 0.7, "{}", r[0].score);
    }

    #[test]
    fn file_hints_count() {
        let o = detect("open the PDF I downloaded yesterday", &["finder"], &|_| {
            false
        })
        .unwrap();
        let mk = |t: &str, age: f64, p| Candidate {
            kind: Kind::File,
            age_days: Some(age),
            ..cand(t, "Downloads", p)
        };
        let r = rank(
            &[
                mk("notes.docx", 0.5, 0),
                mk("invoice.pdf", 0.8, 1),
                mk("old.pdf", 40.0, 2),
            ],
            &o,
        );
        assert_eq!(r[0].cand.title, "invoice.pdf");
    }
}
