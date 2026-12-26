//! Speech that arrives while a request runs.
//!
//! The next utterances queue behind the running request and every one of them runs, in order,
//! with one exception: a request that a request before it already carried out (the same thing
//! said twice, or its own tail). It is skipped only when that request succeeded at the action.
//! After a failure, a refusal or a question the queued utterance runs, because the user is saying
//! it again for a reason. [`drop_reason`] says why one is skipped, so the log can show it. Pure:
//! no app, site or phrase of one demo is named here.

/// Words that say please or hedge and add no request.
const SOFT: &[&str] = &[
    "could", "can", "would", "will", "you", "please", "kindly", "just", "uh", "um", "okay", "ok",
    "so", "now", "again", "quick", "quickly", "for", "me", "the", "a", "an", "to", "and", "then",
    "also", "yeah", "well", "hey", "actually", "maybe", "let's", "lets", "it", "this", "that", "i",
    "want", "wanted", "need", "like", "love", "would", "do", "go", "ahead", "asked", "asking",
    "ask", "said", "told", "i'm", "am", "was", "mean", "meant", "no", "mm", "hmm",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words that carry the request: what is left without please, hedges and pronouns.
fn core(text: &str) -> Vec<String> {
    let mut v: Vec<String> = words(text)
        .into_iter()
        .filter(|w| !SOFT.contains(&w.as_str()))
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

/// What ran for an earlier utterance of this turn: its text, and whether it succeeded at what it
/// did (it ran at least one action and every action went through).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// What was said.
    pub text: String,
    /// The request carried out its action.
    pub succeeded: bool,
}

/// Why a queued utterance is skipped, or `None` when it runs: a request that ran earlier in this
/// turn and succeeded already carries it out.
pub fn drop_reason(text: &str, done: &[Ran]) -> Option<&'static str> {
    if done
        .iter()
        .any(|d| d.succeeded && already_satisfied(text, &d.text))
    {
        return Some("already satisfied by the request that just succeeded");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn ran(text: &str, succeeded: bool) -> Ran {
        Ran {
            text: text.into(),
            succeeded,
        }
    }

    #[test]
    fn acknowledgements_and_fillers_are_requests_like_any_other() {
        for t in [
            "Okay.",
            "Yep.",
            "Um",
            "Uh okay.",
            "Thanks!",
            "So anyways, uh",
            "Yes.",
        ] {
            assert_eq!(drop_reason(t, &[]), None, "{t}");
            assert_eq!(drop_reason(t, &[ran("open Kaggle", true)]), None, "{t}");
        }
    }

    #[test]
    fn a_repeat_is_skipped_only_when_the_request_before_it_succeeded() {
        let said = "Please press cross on finder";
        assert!(drop_reason(said, &[ran("Press Cross on Finder", true)]).is_some());
        // a failure, a refusal or a question: the user says it again for a reason, so it runs
        assert_eq!(
            drop_reason(said, &[ran("Press Cross on Finder", false)]),
            None
        );
        assert_eq!(
            drop_reason("open Kaggle", &[ran("could you open Kaggle", false)]),
            None
        );
        // "I asked you to" said while the first one still ran is that one, not a second tab to close.
        let first = "It didn't go right at all. Close this new tab.";
        assert!(drop_reason("I I asked you to close this tab.", &[ran(first, true)]).is_some());
        // a different request is never skipped
        assert_eq!(drop_reason("scroll up", &[ran("scroll down", true)]), None);
        // paraphrase in another app
        assert!(drop_reason("please scroll down", &[ran("scroll down", true)]).is_some());
        assert_eq!(
            drop_reason("please scroll down", &[ran("scroll down", false)]),
            None
        );
    }
}
