//! Questions answered with one letter and its probability. One token takes a tenth of the time of a
//! written answer, but the probability of a letter is no measure of being right: a small model
//! prefers some letters whatever stands behind them. So a choice among letters is put twice, with
//! the choices in another order, and only an answer that holds in both counts. The lower of the two
//! probabilities is the one that is told.

use crate::planner::Planner;
use serde_json::{json, Value};

/// How many of the likeliest tokens the server is asked for. The letters are looked for among them.
const TOP: u32 = 60;

/// Most controls one question can hold: the letters without `n`, which stands for "none".
pub const MOST: usize = 51;

/// The letters of the controls, in order.
fn ids() -> Vec<char> {
    ('A'..='Z').chain('a'..='z').filter(|c| *c != 'n').collect()
}

/// Whether anything is left to do, by one word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Done {
    /// Probability that everything is done, against something being left.
    pub p: f64,
    /// What part of all probability fell on the two answers at all; low means the model wanted to
    /// say something else and `p` means little.
    pub mass: f64,
}

/// A control picked by one letter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// Index of the control in the list that was given; `None` when none does it, when the words
    /// ask for no press, or when the two orders do not agree.
    pub index: Option<usize>,
    /// Probability of that answer, the lower of the two orders.
    pub p: f64,
    /// Probability that a press of something in view is asked for.
    pub press: f64,
}

const PICK_PROMPT: &str = "You choose the one control on the screen that carries out what the person asked for by a single press. Answer with its letter only. Answer n when no control does it: when they ask to type, scroll, search, open an app or an address, press a key, or close or switch something with no control for it here, when they ask a question, or when they only talk.";

const KIND_PROMPT: &str = "A person speaks near their computer. Say with one letter what they want from it now.
P: press one control that is on the screen (click, select, choose, open an item, a button, a link, a tab in view)
S: search for something, or type a text
O: open an app, a site or an address
M: anything else to do (scroll, close, go back, sound, keys, several things in a row)
Q: an answer to a question
N: nothing: a remark, thanks, a complaint, talk to somebody, or something taken back";

/// Worked examples of [`KIND_PROMPT`]. The things in them are not found on real screens.
const KIND_SHOWN: &[(&str, &str)] = &[
    ("Could you hit the bell up there?", "P"),
    ("Look up kiln repair", "S"),
    ("Well, that took ages.", "N"),
    ("Bring up Paint Shop", "O"),
    ("the third kiln, please", "P"),
    ("Is the walrus file here?", "Q"),
    ("Open Otto and then close it and open Pia", "M"),
    ("Okay.", "N"),
    ("go down a little", "M"),
    ("Open the kiln thread", "P"),
    ("Press the bell, no wait, leave it", "N"),
    ("find me cheap kilns here", "S"),
    ("Why does it always do that?", "N"),
    ("get me out of this window", "M"),
];

/// The question of [`Planner::is_done`]. One plain word is the answer: letters are liked or disliked by
/// the model whatever they stand for, and had to be asked for twice. Measured beside four other forms.
const DONE_PROMPT: &str = "A person asked for something on their computer and a helper has just done a step for it. You see what they asked, what was done, and what the screen shows now (\"(new)\" marks what the step brought up). Decide whether the helper has to do anything more.\nOnly what they asked for counts. Do not think of what they might want next. When they asked to open, show, click, close, switch, play, scroll or go to one thing and that was done, nothing is left. Something is left when a box still has to be filled in, when what was filled in still has to be saved, sent, added or set, when a file is only selected and not open, when a question on the screen waits for an answer, or when only a part of what they asked for was done.\nAnswer with one word.\ndone: nothing is left to do: what they asked for has been done\nmore: a further step is needed before it is done";

/// Worked examples of [`DONE_PROMPT`]. The things in them are not found on real screens.
const DONE_SHOWN: &[(&str, &str)] = &[
    ("They asked: \"open Paint Shop\"\nDone so far: Opened Paint Shop.\n\nThe screen now (Paint Shop, Untitled):\nButton \"New\" (new)\nButton \"Brush\" (new)\nImage \"Canvas\" (new)", "done"),
    ("They asked: \"open the walrus report\"\nDone so far: I clicked Walrus report.odt.\n\nThe screen now (Files, Papers):\nTextField \"Search\"\nCell \"Walrus report.odt\", selected (new)\nCell \"Otter list.odt\"", "more"),
    ("They asked: \"click on kiln prices\"\nDone so far: I clicked Kiln prices.\n\nThe screen now (Browser, Kiln prices):\nLink \"Home\"\nHeading \"Kiln prices 2031\" (new)\nButton \"Buy\" (new)\nTextField \"Your town\" (new)", "done"),
    ("They asked: \"put the kiln at 340 degrees\"\nDone so far: I clicked Settings.\n\nThe screen now (Kiln, Settings):\nRadioButton \"Settings\", selected\nTextField \"Degrees\" holds \"20\" (new)\nButton \"Apply\" (new)", "more"),
    ("They asked: \"put the kiln at 340 degrees\"\nDone so far: I clicked Settings. Typed \"340\" into the box \"Degrees\". Did a click on \"Apply\".\n\nThe screen now (Kiln, Settings):\nTextField \"Degrees\" holds \"340\"\nButton \"Apply\"\nStaticText \"Kiln at 340\" (new)", "done"),
    ("They asked: \"write Otto that I'm late\"\nDone so far: Typed \"I'm late\" into the box \"Message Otto\".\n\nThe screen now (Pigeon, Otto):\nTextArea \"Message Otto\" holds \"I'm late\", focused (new)\nButton \"Send\" (new)", "more"),
    ("They asked: \"show me the otter photos\"\nDone so far: I clicked Otters.\n\nThe screen now (Gallery, Otters):\nImage \"Otter in the river\" (new)\nImage \"Two otters\" (new)\nButton \"Share\"", "done"),
    ("They asked: \"turn on the night lamp\"\nDone so far: I clicked Night lamp.\n\nThe screen now (Lamps, Bedroom):\nSwitch \"Night lamp\" is on (new)\nSlider \"Brightness\" holds \"40\"", "done"),
    ("They asked: \"throw the old kiln list away\"\nDone so far: I clicked Delete.\n\nThe screen now (Files, Lists):\nStaticText \"Delete \\\"Old kiln list\\\"?\" (new)\nButton \"Cancel\" (new)\nButton \"Delete\" (new)", "more"),
    ("They asked: \"remind me at nine to feed the walrus\"\nDone so far: Opened Pinboard.\n\nThe screen now (Pinboard, Today):\nButton \"Add note\"\nCell \"Water the fern\"", "more"),
];

/// Most lines of the screen the question holds.
const DONE_LINES: usize = 120;

/// The request and the screen as the long look sees them, without the numbers of the lines: no control
/// is to be named here.
fn without_numbers(shown: &str) -> String {
    let Some((head, screen)) = shown.split_once("\n\nThe screen now ") else {
        return shown.to_string();
    };
    let mut lines = screen.lines();
    let mut out = format!(
        "{head}\n\nThe screen now {}\n",
        lines.next().unwrap_or_default()
    );
    let rows: Vec<&str> = lines
        .filter(|l| !l.trim().is_empty())
        .take(DONE_LINES)
        .map(|l| match l.split_once(' ') {
            Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => rest,
            _ => l,
        })
        .collect();
    out.push_str(&rows.join("\n"));
    out
}

impl Planner {
    /// The probability of each of `answers` as the very next token. `None` when the server gave no
    /// probabilities.
    async fn chances(&self, messages: &[Value], answers: &[&str]) -> Option<Vec<f64>> {
        let r = self.client().one_token(TOP).complete(messages, &[]).await;
        let top = r.ok()?.top_logprobs;
        if top.is_empty() {
            return None;
        }
        Some(
            answers
                .iter()
                .map(|l| {
                    // "A" and " A" are two tokens and one answer.
                    top.iter()
                        .filter(|(t, _)| t.trim() == *l)
                        .map(|(_, lp)| lp.exp())
                        .sum()
                })
                .collect(),
        )
    }

    /// Whether everything that was asked for is done, by one word in a short chat of its own. `shown`
    /// is what [`Planner::next_step`] would be asked with.
    pub async fn is_done(&self, shown: &str) -> Option<Done> {
        let mut m = vec![json!({"role": "system", "content": DONE_PROMPT})];
        for (q, a) in DONE_SHOWN {
            m.push(json!({"role": "user", "content": q}));
            m.push(json!({"role": "assistant", "content": a}));
        }
        m.push(json!({"role": "user", "content": without_numbers(shown)}));
        let p = self.chances(&m, &["done", "more"]).await?;
        let mass = p[0] + p[1];
        Some(Done {
            p: if mass > 0.0 { p[0] / mass } else { 0.0 },
            mass,
        })
    }

    /// The control that does what was asked with one press. `controls` holds at most [`MOST`] lines
    /// such as `button Save`; the rest is not looked at. What kind of request it is comes first.
    pub async fn pick(&self, said: &str, window: &str, controls: &[String]) -> Option<Pick> {
        let none = |press| Pick {
            index: None,
            p: 1.0,
            press,
        };
        let mut kind = vec![json!({"role": "system", "content": KIND_PROMPT})];
        for (q, a) in KIND_SHOWN {
            kind.push(json!({"role": "user", "content": q}));
            kind.push(json!({"role": "assistant", "content": a}));
        }
        kind.push(json!({"role": "user", "content": said}));
        let press = self.chances(&kind, &["P"]).await?[0];
        let n = controls.len().min(MOST);
        if press < 0.5 || n == 0 {
            return Some(none(press));
        }
        let ids = ids();
        let mut answers: Vec<(Option<usize>, f64)> = Vec::new();
        for backwards in [false, true] {
            let order: Vec<usize> = if backwards {
                (0..n).rev().collect()
            } else {
                (0..n).collect()
            };
            let list: String = order
                .iter()
                .zip(&ids)
                .map(|(i, l)| format!("{l}: {}\n", controls[*i]))
                .collect();
            let m = [
                json!({"role": "system", "content": format!("{PICK_PROMPT}\n\nWindow: {window}\n{}", list.trim_end())}),
                json!({"role": "user", "content": format!("Request: {said}")}),
            ];
            let mut asked: Vec<String> = ids[..n].iter().map(char::to_string).collect();
            asked.push("n".into());
            let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
            let p = self.chances(&m, &asked).await?;
            let (best, p) = p
                .into_iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))?;
            answers.push((order.get(best).copied(), p));
        }
        let (a, b) = (answers[0], answers[1]);
        Some(Pick {
            index: a.0.filter(|_| a.0 == b.0),
            p: if a.0 == b.0 { a.1.min(b.1) } else { 0.0 },
            press,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_letter_stands_for_two_things() {
        let ids = ids();
        assert_eq!(ids.len(), MOST);
        assert!(!ids.contains(&'n'));
        assert_eq!(ids[0], 'A');
        assert_eq!(ids[26], 'a');
    }

    #[test]
    fn the_screen_is_shown_without_numbers_and_the_request_untouched() {
        let shown = "They asked: \"press 3\"\nDone so far: Clicked.\n\nThe screen now (Pad, 1):\n1 Button \"3\"\n2 Cell \"4 mugs\" (new)\n";
        assert_eq!(
            without_numbers(shown),
            "They asked: \"press 3\"\nDone so far: Clicked.\n\nThe screen now (Pad, 1):\nButton \"3\"\nCell \"4 mugs\" (new)"
        );
        assert_eq!(without_numbers("x"), "x");
        for (q, a) in DONE_SHOWN {
            assert!(
                q.contains("Done so far: ") && ["done", "more"].contains(a),
                "{q}"
            );
        }
    }
}
