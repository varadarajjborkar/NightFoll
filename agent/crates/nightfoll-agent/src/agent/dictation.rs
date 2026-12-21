//! Dictated text keeps all its words. "Could you please type in there what I'm saying, like hi,
//! how how are you? What's on your mind today? Just add in there" is two sentences; the planner
//! typed the first only (13:32 demo). When the text the planner wants to type is a strict part of
//! what was dictated after the cue, the dictated tail is typed, without hesitations, doubled
//! words and the closing instruction.

use nf_core_types::ToolCall;
use serde_json::json;

/// Words after which the dictated text begins.
const STRONG_CUES: &[&str] = &["like", "saying", "says", "following", "reads"];
/// Verbs whose object is the dictated text.
const TYPE_CUES: &[&str] = &[
    "type", "write", "input", "put", "say", "text", "dictate", "enter",
];
/// Words between the cue verb and the text ("type in there, hi").
const FRAME: &[&str] = &[
    "in", "out", "down", "there", "here", "into", "this", "that", "it", "for", "me", "the", "box",
    "field", "text", "what", "i'm", "i", "am", "saying", "is",
];
const HESITATION: &[&str] = &["uh", "um", "umm", "uhh", "erm", "hmm"];
/// Words of a closing instruction ("just add in there", "and send it").
const CLOSING: &[&str] = &[
    "just", "a", "add", "in", "there", "it", "that", "please", "then", "and", "type", "enter",
    "now", "put", "write", "here", "this", "okay", "ok", "thanks", "thank", "you", "so", "yeah",
];

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
}

/// The dictated text of `request`, cleaned, or `None` when there is no cue.
pub(crate) fn dictated(request: &str) -> Option<String> {
    let words: Vec<&str> = request.split_whitespace().collect();
    let start = words
        .iter()
        .position(|w| STRONG_CUES.contains(&norm(w).as_str()))
        .map(|i| i + 1)
        .or_else(|| {
            let v = words
                .iter()
                .position(|w| TYPE_CUES.contains(&norm(w).as_str()))?;
            let mut i = v + 1;
            // "type in there, hi": the text starts after the comma that ends the frame
            if let Some(c) = words
                .iter()
                .enumerate()
                .skip(v)
                .take(6)
                .find(|(_, w)| w.ends_with(','))
            {
                return Some(c.0 + 1);
            }
            while i < words.len() && FRAME.contains(&norm(words[i]).as_str()) {
                i += 1;
            }
            Some(i)
        })?;
    // "what I'm saying like uh hi": cues and hesitations in a row are all lead-in
    let mut start = start;
    while start < words.len() {
        let n = norm(words[start]);
        if STRONG_CUES.contains(&n.as_str()) || HESITATION.contains(&n.as_str()) {
            start += 1;
        } else {
            break;
        }
    }
    let tail: Vec<&str> = words[start.min(words.len())..].to_vec();
    // leading hesitations
    let mut tail: Vec<&str> = tail
        .into_iter()
        .skip_while(|w| HESITATION.contains(&norm(w).as_str()))
        .collect();
    // hesitations inside, and a word said twice in a row
    let mut clean: Vec<&str> = Vec::new();
    for w in tail.drain(..) {
        let n = norm(w);
        if n.is_empty() || HESITATION.contains(&n.as_str()) {
            continue;
        }
        if clean.last().is_some_and(|p| norm(p) == n) {
            // keep the punctuation of the second one
            clean.pop();
        }
        clean.push(w);
    }
    // a closing sentence that only instructs ("Just add in there.")
    let text = clean.join(" ");
    let mut sentences: Vec<&str> = split_sentences(&text);
    while sentences.len() > 1
        && sentences.last().is_some_and(|s| {
            let ws: Vec<String> = s
                .split_whitespace()
                .map(norm)
                .filter(|w| !w.is_empty())
                .collect();
            !ws.is_empty() && ws.iter().all(|w| CLOSING.contains(&w.as_str()))
        })
    {
        sentences.pop();
    }
    let out = sentences.join(" ").trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// Sentences with their end marks.
fn split_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, '.' | '?' | '!') {
            let end = i + c.len_utf8();
            out.push(text[from..end].trim());
            from = end;
        }
    }
    if from < text.len() && !text[from..].trim().is_empty() {
        out.push(text[from..].trim());
    }
    out
}

fn words_of(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(norm)
        .filter(|w| !w.is_empty())
        .collect()
}

/// The text to type instead of `planned`, when `planned` is only a part of what was dictated.
pub(crate) fn fix(request: &str, planned: &str) -> Option<String> {
    let said = dictated(request)?;
    let p = words_of(planned);
    // Only a lost sentence is put back: the planned text must be exactly the first sentence or
    // sentences of the dictation, with at least one more sentence after them. A trimmed frame
    // ("into the document please") or a shortened greeting is the planner's choice.
    let sents = split_sentences(&said);
    if p.is_empty() || sents.len() < 2 {
        return None;
    }
    let mut acc: Vec<String> = Vec::new();
    for s in &sents[..sents.len() - 1] {
        acc.extend(words_of(s));
        if acc == p {
            return Some(said);
        }
    }
    None
}

/// Rewrite the `ui_type` calls of a plan.
pub(crate) fn fix_calls(request: &str, calls: &mut [ToolCall]) -> usize {
    let mut n = 0;
    for c in calls.iter_mut().filter(|c| c.name == "ui_type") {
        let Some(t) = c.arguments.get("text").and_then(|t| t.as_str()) else {
            continue;
        };
        if let Some(full) = fix(request, t) {
            if let Some(o) = c.arguments.as_object_mut() {
                o.insert("text".into(), json!(full));
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_dictation_keeps_both_sentences() {
        let said = "Yeah. Uh could you please uh i input there what I'm saying like uh hi, how how are you? Uh what's in a mind today? Just a add in there.";
        assert_eq!(
            dictated(said).as_deref(),
            Some("hi, how are you? what's in a mind today?")
        );
        assert_eq!(
            fix(said, "hi, how are you?").as_deref(),
            Some("hi, how are you? what's in a mind today?")
        );
    }

    #[test]
    fn paraphrases_and_other_apps() {
        let said = "please write in the note, um the meeting moved to friday, friday afternoon actually. Bring the slides. Just type it there.";
        assert_eq!(
            fix(said, "the meeting moved to friday afternoon actually.").as_deref(),
            Some("the meeting moved to friday afternoon actually. Bring the slides.")
        );
        assert_eq!(
            dictated("type in there, uh hey what's up, whatcha doing?").as_deref(),
            Some("hey what's up, whatcha doing?")
        );
    }

    #[test]
    fn a_full_or_different_text_is_left_alone() {
        let said = "could you please type in there hi there this is a test";
        assert_eq!(fix(said, "hi there this is a test"), None);
        // the planner's own words are kept when they are not part of the dictation
        assert_eq!(fix(said, "Hello world, completely different"), None);
        assert_eq!(fix("close the tab", "x"), None);
    }
}
