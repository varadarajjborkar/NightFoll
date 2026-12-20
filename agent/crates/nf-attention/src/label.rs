//! Matching a spoken name against the labels visible on screen.
//!
//! Layers, strongest first: the same words (case folded), the same letters run together, the
//! same words with a plural, the same sound ([`nf_fuzzy::sound_key`]), and a bounded edit
//! distance on the sound keys that must also keep the consonant skeleton roughly. The pool is
//! tiny and the user is looking at it, so the bar is lower than for app names ("shots" finds
//! "Shorts"); two near-equal candidates are still a question, never a guess.

use crate::model::{Attention, WindowView};
use nf_fuzzy::{levenshtein, similarity, skeleton, sound_key, words};
use nf_screen::Element;

/// Scores of the layers.
pub mod score {
    /// The same words.
    pub const EXACT: u32 = 100;
    /// The same letters without spaces.
    pub const JOINED: u32 = 95;
    /// Same words, one side plural.
    pub const PLURAL: u32 = 92;
    /// The spoken words start the label ("Subscriptions" for "Subscriptions (3)").
    pub const PREFIX: u32 = 88;
    /// The same sound key.
    pub const SOUND: u32 = 85;
    /// Close sound keys, similar consonants; minus 3 per edit.
    pub const LOOSE: u32 = 76;
    /// The lowest score that counts as a match.
    pub const MIN: u32 = 70;
}

const DROP: &[&str] = &[
    "the", "a", "an", "my", "that", "this", "on", "of", "for", "please", "one", "ones", "to", "in",
    "screen", "tab", "button", "link", "page", "section", "option", "icon", "item", "menu",
];

/// Words of a request name without articles and kind-of-thing words.
pub fn name_words(s: &str) -> Vec<String> {
    words(s)
        .into_iter()
        .filter(|w| !DROP.contains(&w.as_str()))
        .collect()
}

fn allowed_edits(n: usize) -> usize {
    match n {
        0..=6 => 1,
        7..=10 => 2,
        _ => 3,
    }
}

fn singular(w: &str) -> &str {
    if w.len() > 3 {
        w.strip_suffix('s').unwrap_or(w)
    } else {
        w
    }
}

/// Score `spoken` (name words) against `label` (the words of a visible label), or `None`.
fn score_words(spoken: &[String], label: &[String]) -> Option<u32> {
    if spoken.is_empty() || label.is_empty() {
        return None;
    }
    if spoken == label {
        return Some(score::EXACT);
    }
    let (sq, lq) = (spoken.concat(), label.concat());
    if sq == lq {
        return Some(score::JOINED);
    }
    let sing = |v: &[String]| {
        v.iter()
            .map(|w| singular(w).to_string())
            .collect::<Vec<_>>()
    };
    if sing(spoken) == sing(label) {
        return Some(score::PLURAL);
    }
    let (sn, ln) = (sq.chars().count(), lq.chars().count());
    // Under four letters only exact words count ("ben" is not "bin").
    if sn < 4 || ln < 3 {
        return None;
    }
    if label.len() > spoken.len() && label[..spoken.len()] == *spoken {
        return Some(score::PREFIX);
    }
    let (sk, lk) = (sound_key(&sq), sound_key(&lq));
    if sk.chars().next() != lk.chars().next() {
        return None;
    }
    if sk == lk {
        return Some(score::SOUND);
    }
    let n = sk.chars().count().max(lk.chars().count());
    // A word added or dropped is another phrase, except for one-word names.
    let shape = spoken.len() == label.len() || spoken.len() == 1 || label.len() == 1;
    if !shape {
        return None;
    }
    let d = levenshtein(&sk, &lk);
    if d <= allowed_edits(n) && similarity(&skeleton(&sk), &skeleton(&lk)) >= 0.7 {
        return Some(score::LOOSE - 3 * d as u32);
    }
    None
}

/// Score one visible label against a spoken name; the best of the whole label, its lead (text
/// before a separator) and, for a long label, the span of its leading words as many as were
/// spoken.
pub fn label_score(spoken: &str, label: &str) -> Option<u32> {
    let s = name_words(spoken);
    if s.is_empty() {
        return None;
    }
    let cut = [" | ", ", ", "\n"]
        .iter()
        .filter_map(|p| label.find(p))
        .min()
        .unwrap_or(label.len());
    let lead = label[..cut].trim();
    let mut best: Option<u32> = None;
    for text in [lead, label] {
        let l = words(text);
        // The whole text, or its leading words as many as were spoken (only an exact lead).
        if let Some(sc) = score_words(&s, &l) {
            best = best.max(Some(sc));
        }
        for n in [s.len(), s.len() + 1] {
            if n < l.len() {
                if let Some(sc) = score_words(&s, &l[..n]).filter(|c| *c >= score::JOINED) {
                    best = best.max(Some(sc));
                }
            }
        }
    }
    best.filter(|b| *b >= score::MIN)
}

/// A visible element that matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Index of the window in [`Attention::windows`].
    pub window: usize,
    /// Element ref.
    pub r#ref: String,
    /// Its label.
    pub label: String,
    /// Its role.
    pub role: String,
    /// Match score.
    pub score: u32,
    /// Where the element is (x, y, w, h).
    pub frame: Option<(i64, i64, i64, i64)>,
}

fn clickable(e: &Element) -> bool {
    e.is_actionable()
        && !matches!(
            e.role.as_str(),
            "MenuItem" | "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit"
        )
}

fn in_view(w: &WindowView, e: &Element) -> bool {
    match e.frame {
        Some((x, y, fw, fh)) => {
            let r = crate::model::Rect {
                x: x as f64,
                y: y as f64,
                w: fw as f64,
                h: fh as f64,
            };
            r.overlap(&w.bounds) >= r.area() * 0.5 && r.area() > 0.0
        }
        None => true,
    }
}

impl Attention {
    /// Visible elements of the attended windows (best window first) that match `spoken`, best
    /// first. Only elements that lie inside their window count; the same label twice in a window
    /// is one hit (the one in view, then the larger).
    pub fn find_visible(&self, spoken: &str) -> Vec<Hit> {
        let mut hits: Vec<Hit> = Vec::new();
        for (wi, w) in self.windows.iter().enumerate() {
            if !w.is_visible() || w.host {
                continue;
            }
            for e in w.elements.iter().filter(|e| clickable(e) && in_view(w, e)) {
                let Some(sc) = label_score(spoken, &e.label) else {
                    continue;
                };
                let hit = Hit {
                    window: wi,
                    r#ref: e.r#ref.clone(),
                    label: e.label.clone(),
                    role: e.role.clone(),
                    score: sc,
                    frame: e.frame,
                };
                let area = |h: &Hit| h.frame.map_or(0, |f| f.2 * f.3);
                match hits
                    .iter_mut()
                    .find(|h| h.window == wi && h.label.eq_ignore_ascii_case(&hit.label))
                {
                    Some(old) if area(&hit) > area(old) => *old = hit,
                    Some(_) => {}
                    None => hits.push(hit),
                }
            }
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.window.cmp(&b.window)));
        hits
    }

    /// The one element to click for `spoken`, or `Err(candidates)` when two different labels fit
    /// about equally (a question for the caller) and `Ok(None)` when nothing fits.
    pub fn pick_visible(&self, spoken: &str) -> Result<Option<Hit>, Vec<Hit>> {
        pick_hits(self.find_visible(spoken))
    }
}

/// The one hit to use out of `hits` (best first), or the close candidates when two different
/// labels of the best window fit about equally, or `Ok(None)` for no hit.
pub fn pick_hits(hits: Vec<Hit>) -> Result<Option<Hit>, Vec<Hit>> {
    {
        let Some(best) = hits.first() else {
            return Ok(None);
        };
        let close: Vec<Hit> = hits
            .iter()
            .filter(|h| best.score - h.score < 6 && h.window == best.window)
            .cloned()
            .collect();
        if close.len() > 1 {
            return Err(close);
        }
        Ok(Some(best.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Inputs, Snapshot};
    use serde_json::json;

    #[test]
    fn speech_errors_find_the_visible_label() {
        for (said, label) in [
            ("shots", "Shorts"),
            ("Shorts", "Shorts"),
            ("subscription", "Subscriptions"),
            ("subscriptions", "Subscriptions"),
            ("the history tab", "History"),
            ("your channel", "Your channel"),
            ("home", "Home"),
            ("trending", "Trending"),
            ("explor", "Explore"),
        ] {
            assert!(label_score(said, label).is_some(), "{said} vs {label}");
        }
        assert!(label_score("shots", "Shorts").unwrap() < score::EXACT);
    }

    #[test]
    fn unrelated_or_short_names_do_not_match() {
        for (said, label) in [
            ("ben", "bin"),
            ("shorts", "Home"),
            ("shorts", "Settings"),
            ("home", "Homes and gardens now"),
            ("like", "Library"),
            ("dock", "lock"),
        ] {
            assert_eq!(label_score(said, label), None, "{said} vs {label}");
        }
    }

    fn youtube() -> Attention {
        let tree = "e1 Button \"Guide\" @0,60,40,40\n\
            e2 Link \"Home\" @0,100,200,40\n\
            e3 Link \"Shorts\" @0,140,200,40\n\
            e4 Link \"Subscriptions\" @0,180,200,40\n\
            e5 Link \"Shorts\" @0,2000,200,40\n\
            e6 SearchField \"Search\" @300,10,400,40\n\
            e7 Link \"You\" @0,220,200,40";
        Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Terminal"},
                "windows": [
                    {"id": 1, "app": "Terminal", "title": "nightfoll", "x": 0, "y": 0, "w": 500, "h": 300, "visible": 1.0, "focused": true},
                    {"id": 2, "app": "Google Chrome", "title": "YouTube", "x": 0, "y": 0, "w": 1200, "h": 800, "visible": 0.8}
                ],
                "trees": [{"window": 2, "tree": tree}],
            })),
            Inputs {
                host_apps: vec!["Terminal".into()],
                ..Inputs::default()
            },
        )
    }

    #[test]
    fn open_shots_finds_the_shorts_link_in_the_window_behind_the_terminal() {
        let a = youtube();
        let hit = a.pick_visible("shots").unwrap().unwrap();
        assert_eq!(hit.r#ref, "e3", "{hit:?}");
        assert_eq!(hit.label, "Shorts");
        let hit = a.pick_visible("subscriptions").unwrap().unwrap();
        assert_eq!(hit.r#ref, "e4");
        // a text field is never the target, a missing name is nothing
        assert_eq!(a.pick_visible("search"), Ok(None));
        assert_eq!(a.pick_visible("spotify"), Ok(None));
    }

    #[test]
    fn two_different_near_labels_are_a_question() {
        let a = Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Safari"},
                "windows": [{"id": 1, "app": "Safari", "title": "x", "x": 0, "y": 0, "w": 900, "h": 600, "visible": 1.0, "focused": true}],
                "trees": [{"window": 1, "tree": "e1 Link \"Shorts\" @0,0,50,20\ne2 Link \"Shoots\" @0,30,50,20"}],
            })),
            Inputs::default(),
        );
        assert!(a.pick_visible("shots").is_err());
    }
}
