//! Speech that arrives while a request runs.
//!
//! The next utterances queue behind the running request. The demo of 2026-12-21 showed that some
//! of them should never run: "Okay." and "Yep." said to the room, and a request the running one
//! already carries out (the same thing said twice, or its own tail). [`drop_reason`] says why a
//! queued utterance is skipped, so the log can show it; everything else runs in order. Pure: no
//! app, site or phrase of one demo is named here.

/// Words that acknowledge or hesitate and ask for nothing.
const ACK: &[&str] = &[
    "uh",
    "uhh",
    "um",
    "umm",
    "er",
    "erm",
    "ah",
    "oh",
    "hmm",
    "hm",
    "mm",
    "mhm",
    "huh",
    "okay",
    "ok",
    "alright",
    "right",
    "so",
    "well",
    "yeah",
    "yep",
    "yup",
    "yes",
    "sure",
    "fine",
    "good",
    "great",
    "cool",
    "nice",
    "perfect",
    "thanks",
    "thank",
    "you",
    "got",
    "it",
    "i",
    "see",
    "understood",
    "noted",
    "exactly",
    "correct",
    "wow",
    "anyway",
    "anyways",
    "all",
    "know",
    "like",
    "then",
    "now",
    "alrighty",
    "super",
    "awesome",
    "no",
    "problem",
];

/// Words that say please or hedge and add no request.
const SOFT: &[&str] = &[
    "could", "can", "would", "will", "you", "please", "kindly", "just", "uh", "um", "okay", "ok",
    "so", "now", "again", "quick", "quickly", "for", "me", "the", "a", "an", "to", "and", "then",
    "also", "yeah", "well", "hey", "actually", "maybe", "let's", "lets", "it", "this", "that", "i",
    "want", "wanted", "need", "like", "love", "would", "do", "go", "ahead",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether the utterance is only an acknowledgement or a hesitation ("Okay.", "Yep.", "Yeah, got
/// it", "Thanks"): nothing to run.
pub fn is_acknowledgement(text: &str) -> bool {
    let w = words(text);
    !w.is_empty() && w.iter().all(|x| ACK.contains(&x.as_str()))
}

/// The words that carry the request: what is left without please, hedges and pronouns.
fn core(text: &str) -> Vec<String> {
    let mut v: Vec<String> = words(text)
        .into_iter()
        .filter(|w| !SOFT.contains(&w.as_str()) && !ACK.contains(&w.as_str()))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Whether `queued` asks for what `done` (a request that ran or runs) already carries out: the
/// same core words, or its core words all inside the other's with at least two of them (the
/// speech engine cut one sentence into two, or the speaker said it again while it ran).
pub fn already_satisfied(queued: &str, done: &str) -> bool {
    let (q, d) = (core(queued), core(done));
    if q.is_empty() || d.is_empty() {
        return false;
    }
    if q == d {
        return true;
    }
    q.len() >= 2 && q.iter().all(|w| d.contains(w))
}

/// Why a queued utterance is skipped, or `None` when it runs. `standing_offer`: an offer waits
/// for a "yes", so an acknowledgement is an answer and is kept. `done`: the texts of the
/// requests that ran or are running in this turn.
pub fn drop_reason(text: &str, standing_offer: bool, done: &[String]) -> Option<&'static str> {
    if !standing_offer && is_acknowledgement(text) {
        return Some("acknowledgement");
    }
    if done.iter().any(|d| already_satisfied(text, d)) {
        return Some("already satisfied by the running request");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgements_and_fillers_are_not_requests() {
        for t in [
            "Okay.",
            "Yep.",
            "Yeah.",
            "Uh okay.",
            "Yeah, got it.",
            "Thanks!",
            "Sure",
            "Hmm, right.",
            "Alright, cool.",
            "Mm-hmm",
            "I see.",
            "Perfect, thank you",
        ] {
            assert!(is_acknowledgement(t), "{t}");
        }
        for t in [
            "Okay, close the tab.",
            "Yes close it",
            "Okay pause the video",
            "scroll up",
            "no, the other one",
            "",
        ] {
            assert!(!is_acknowledgement(t), "{t}");
        }
    }

    #[test]
    fn a_request_the_running_one_carries_is_satisfied() {
        let run = "Could you please open uh Kaggle quick.";
        for t in [
            "Open Kaggle.",
            "please open Kaggle for me",
            "Kaggle open uh",
        ] {
            assert!(already_satisfied(t, run), "{t}");
        }
        // other requests are not
        for t in ["open Reddit", "close Kaggle", "scroll down", "open"] {
            assert!(!already_satisfied(t, run), "{t}");
        }
        assert!(already_satisfied(
            "mute the audio",
            "could you mute the audio please"
        ));
        assert!(!already_satisfied(
            "unmute the audio",
            "could you mute the audio please"
        ));
    }

    #[test]
    fn an_answer_to_a_standing_offer_is_kept() {
        assert_eq!(drop_reason("Yes.", false, &[]), Some("acknowledgement"));
        assert_eq!(drop_reason("Yes.", true, &[]), None);
        assert_eq!(
            drop_reason("open Kaggle", true, &["please open Kaggle".into()]),
            Some("already satisfied by the running request")
        );
    }
}
