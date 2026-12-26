//! "Remove see you then from that", "change Monday to Tuesday": a part of a text that stands in a
//! box already. The part is found by sound, since speech recognition writes "C U then". Any app, any
//! box; the box is written anew as a whole, and never when it can not be read as a whole.

use super::*;
use nf_screen::Element;

/// What to do with a part of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    part: String,
    /// What comes in its place, empty to take it out.
    put: String,
}

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
}

/// Read such a request.
fn asked(text: &str) -> Option<Edit> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| bare(w)).collect();
    let lead = low
        .iter()
        .take_while(|w| {
            matches!(
                w.as_str(),
                "" | "uh"
                    | "um"
                    | "no"
                    | "okay"
                    | "ok"
                    | "so"
                    | "and"
                    | "now"
                    | "please"
                    | "could"
                    | "can"
                    | "you"
                    | "would"
                    | "just"
                    | "yeah"
                    | "also"
                    | "actually"
            )
        })
        .count();
    let (raw, low) = (&raw[lead..], &low[lead..]);
    let verb = low.first()?.as_str();
    let clean = |w: &[&str]| -> String {
        w.join(" ")
            .trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
            .to_string()
    };
    // "the word hello", "that see you then"
    let from = 1 + low[1..]
        .iter()
        .take_while(|w| {
            matches!(
                w.as_str(),
                "that" | "the" | "word" | "words" | "part" | "out"
            )
        })
        .count();
    match verb {
        "remove" | "delete" | "erase" | "cut" | "take" => {
            // "... from that part", "... out of the message"
            let end = low
                .iter()
                .rposition(|w| w == "from")
                .filter(|i| *i > from && low.len() - i <= 5)
                .or_else(|| {
                    low.windows(2)
                        .position(|p| p[0] == "out" && p[1] == "of")
                        .filter(|i| *i > from)
                })
                .unwrap_or(low.len());
            let part = clean(raw.get(from..end)?);
            (!part.is_empty()).then_some(Edit {
                part,
                put: String::new(),
            })
        }
        "replace" | "change" | "swap" => {
            let mid = low
                .iter()
                .position(|w| matches!(w.as_str(), "with" | "to" | "by" | "into"))
                .filter(|i| *i > from)?;
            let part = clean(raw.get(from..mid)?);
            let put = clean(raw.get(mid + 1..)?);
            (!part.is_empty() && !put.is_empty()).then_some(Edit { part, put })
        }
        _ => None,
    }
}

/// How a word sounds: single letters and digits are read out as people say them.
fn sound(w: &str) -> String {
    let w = bare(w);
    let said = match w.as_str() {
        "c" => "see",
        "u" => "you",
        "r" => "are",
        "y" => "why",
        "b" => "be",
        "2" | "too" | "two" => "to",
        "4" | "four" => "for",
        x => x,
    };
    nf_fuzzy::sound_key(said)
}

/// The text without the part, or with what comes in its place. `None` when it is not in there, or
/// more than once.
fn edited(value: &str, e: &Edit) -> Option<String> {
    let words: Vec<(usize, &str)> = value
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - value.as_ptr() as usize, w))
        .collect();
    let want: String = e.part.split_whitespace().map(sound).collect();
    let n = e.part.split_whitespace().count();
    if want.is_empty() {
        return None;
    }
    let mut hits: Vec<(f64, usize, usize)> = Vec::new();
    for len in n.saturating_sub(1).max(1)..=n + 1 {
        for i in 0..(words.len() + 1).saturating_sub(len) {
            let got: String = words[i..i + len].iter().map(|(_, w)| sound(w)).collect();
            let s = nf_fuzzy::similarity(&want, &got);
            if s >= 0.85 {
                hits.push((s, i, i + len));
            }
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, i, j) = *hits.first()?;
    if hits
        .iter()
        .any(|(s, a, b)| *s >= best && (*b <= i || *a >= j))
    {
        return None;
    }
    let from = words[i].0;
    let to = words[j - 1].0 + words[j - 1].1.len();
    let before = &value[..from];
    let after = &value[to..];
    let out = if e.put.is_empty() {
        format!("{} {}", before.trim_end(), after.trim_start())
    } else {
        // The stop at the end of the part stays.
        let last = words[j - 1].1;
        let stop = &last[last.trim_end_matches(['.', ',', '!', '?']).len()..];
        format!("{before}{}{stop}{after}", e.put)
    };
    Some(out.trim().to_string())
}

/// For the test that throws words at everything that reads them.
#[cfg(test)]
pub(super) fn try_words(said: &str, value: &str) -> Option<String> {
    edited(&format!("{value} {said}"), &asked(said)?)
}

impl Agent {
    /// The calls that take a part out of the text in hand or put another in its place.
    pub(super) async fn edit_text(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        let e = asked(text)?;
        let els = self.fresh_screen(cancel, rep).await;
        let boxes = || els.iter().filter(|b| b.is_text_input() && b.enabled);
        let typed = self
            .drafts
            .recent(Duration::from_secs(180))
            .map(|d| d.text)
            .unwrap_or_default();
        // The tree shows the start of a long text only: what was typed a moment ago is known whole.
        let whole = |b: &Element| -> Option<String> {
            let v = b.value.trim();
            let cut = v.strip_suffix("...").or_else(|| v.strip_suffix('\u{2026}'));
            match cut {
                Some(start) => typed.starts_with(start.trim()).then(|| typed.clone()),
                None => (!v.is_empty()).then(|| v.to_string()),
            }
        };
        let fits = |b: &&Element| whole(b).and_then(|v| edited(&v, &e));
        let (hit, new) = boxes()
            .filter(|b| b.focused)
            .chain(boxes().filter(|b| !b.focused))
            .find_map(|b| Some((Some(b), fits(&b)?)))
            // A box that does not tell its text, right after something was typed into it.
            .or_else(|| {
                let silent = boxes().any(|b| b.focused && b.value.trim().is_empty());
                silent
                    .then(|| edited(&typed, &e))
                    .flatten()
                    .map(|n| (None, n))
            })?;
        rep.rules.push("own.edit_text".into());
        let all = if self.platform == Platform::MacOs {
            "cmd+a"
        } else {
            "ctrl+a"
        };
        let mut calls = Vec::new();
        if let Some(b) = hit.filter(|b| !b.focused) {
            calls.push(ToolCall::new("ui_click", json!({ "ref": b.r#ref })));
        }
        calls.push(ToolCall::new("ui_key", json!({ "chord": all })));
        calls.push(if new.is_empty() {
            ToolCall::new("ui_key", json!({ "chord": "backspace" }))
        } else {
            ToolCall::new("ui_type", json!({ "text": new }))
        });
        Some(calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: &str, value: &str) -> Option<String> {
        edited(value, &asked(t)?)
    }

    // "It needs typing skills" (demo of 26 December): this typed the words of the request.
    #[test]
    fn a_part_is_taken_out_as_it_sounds() {
        let v = "alright cool. See you then.";
        assert_eq!(
            e("Remove C U then from that part.", v).as_deref(),
            Some("alright cool.")
        );
        assert_eq!(
            e("Could you delete see you then", v).as_deref(),
            Some("alright cool.")
        );
        assert_eq!(
            e("remove the word alright", v).as_deref(),
            Some("cool. See you then.")
        );
        assert_eq!(e("remove the second image", v), None);
        assert_eq!(e("delete this chat", v), None);
        assert_eq!(e("open see you then", v), None);
    }

    #[test]
    fn a_part_is_put_in_other_words() {
        let v = "Lunch on Monday, at two.";
        assert_eq!(
            e("change Monday to Tuesday", v).as_deref(),
            Some("Lunch on Tuesday, at two.")
        );
        assert_eq!(
            e("replace lunch with dinner", v).as_deref(),
            Some("dinner on Monday, at two.")
        );
        assert_eq!(e("change the volume to 20", v), None);
    }

    #[test]
    fn what_stands_there_twice_is_not_guessed() {
        assert_eq!(e("remove hello", "hello and hello"), None);
        assert_eq!(e("remove hello", "hello").as_deref(), Some(""));
    }
}
