//! The answer to "Models: left or right?": a place, a name or a number, in the few words people
//! use for it. What was asked about is remembered, so nothing is guessed from the words alone.

use super::*;
use nf_screen::{Choice, Element};

/// How long an answer may take.
const TTL: Duration = Duration::from_secs(150);

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Words of an answer that say nothing of which one.
const AROUND: &[&str] = &[
    "the", "one", "on", "at", "in", "to", "side", "of", "page", "screen", "that", "this", "is",
    "it", "it's", "click", "select", "choose", "pick", "open", "press", "tap", "please", "no",
    "yes", "yeah", "yep", "okay", "ok", "i", "mean", "meant", "want", "you", "uh", "um", "just",
    "could", "can", "would", "so", "now", "a", "an", "and", "my", "said", "hand", "corner", "part",
    "which", "option", "there", "go", "with", "for", "me", "oh", "well", "asked", "like", "option",
];

/// The place an answer names.
fn place(w: &str) -> Option<&'static str> {
    Some(match w {
        "left" | "leftmost" => "left",
        "right" | "rightmost" => "right",
        "top" | "upper" | "above" | "higher" | "up" => "top",
        "bottom" | "lower" | "below" | "down" => "bottom",
        "middle" | "center" | "centre" | "between" => "middle",
        _ => return None,
    })
}

/// The choice an answer means: by its name, else by its place. `at` holds where each one is.
fn meant(text: &str, choices: &[Choice], at: &[Option<(i64, i64)>]) -> Option<usize> {
    // "Click on the models one, not the second one": what comes after "not" is the other.
    let low = text.to_lowercase();
    let said = low.split(" not ").next().unwrap_or(&low);
    let w = words(said);
    if w.is_empty() || w.len() > 18 {
        return None;
    }
    let lead: Vec<Vec<String>> = choices
        .iter()
        .map(|c| words(c.label.split(" | ").next().unwrap_or("")))
        .collect();
    let named: Vec<usize> = (0..choices.len())
        .filter(|i| !lead[*i].is_empty() && lead[*i].iter().all(|x| w.contains(x)))
        .collect();
    let rest: Vec<&String> = w
        .iter()
        .filter(|x| !AROUND.contains(&x.as_str()) && !lead.iter().any(|l| l.contains(x)))
        .collect();
    // Anything else in it is a request of its own.
    if rest.iter().any(|x| place(x).is_none()) {
        return None;
    }
    let mut spots: Vec<&str> = rest.iter().filter_map(|x| place(x)).collect();
    spots.dedup();
    let among: Vec<usize> = if named.is_empty() {
        (0..choices.len()).collect()
    } else {
        named
    };
    match (among.as_slice(), spots.as_slice()) {
        ([one], _) => Some(*one),
        (many, [spot]) => {
            let mut p: Vec<(i64, usize)> = many
                .iter()
                .map(|i| {
                    at[*i].map(|(x, y)| {
                        let v = match *spot {
                            "left" => x,
                            "right" => -x,
                            "bottom" => -y,
                            _ => y,
                        };
                        (v, *i)
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            p.sort_unstable();
            if *spot == "middle" {
                return (p.len() == 3).then(|| p[1].1);
            }
            // Two in one column are not told apart by "left".
            (p[1].0 - p[0].0 > 24).then_some(p[0].1)
        }
        _ => None,
    }
}

/// The same description with left and right changed over: people mix the two up.
pub(super) fn mirrored(desc: &str) -> Option<String> {
    let w: Vec<&str> = desc.split_whitespace().collect();
    let has = |x: &str| w.iter().any(|y| y.eq_ignore_ascii_case(x));
    if has("left") == has("right") {
        return None;
    }
    Some(
        w.iter()
            .map(|y| match y.to_lowercase().as_str() {
                "left" => "right",
                "right" => "left",
                _ => y,
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// "Click on it", "yeah go press that", and nothing more.
fn presses_it(text: &str) -> bool {
    let low = text.to_lowercase();
    let w: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            !matches!(
                *w,
                "" | "uh"
                    | "um"
                    | "go"
                    | "yeah"
                    | "yes"
                    | "okay"
                    | "ok"
                    | "please"
                    | "and"
                    | "just"
                    | "ahead"
                    | "then"
                    | "now"
                    | "on"
                    | "could"
                    | "can"
                    | "you"
                    | "so"
            )
        })
        .collect();
    matches!(
        w.as_slice(),
        ["click" | "press" | "select" | "tap" | "open", "it" | "that"]
    )
}

impl Agent {
    /// The last question in short form, while it still waits for its answer.
    pub(super) fn standing_question(&self) -> Option<String> {
        let g = self.asked_which.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .filter(|(at, _, _)| at.elapsed() < TTL)
            .map(|(_, _, c)| nf_screen::short_question(c, &self.known_elements()))
    }

    /// "Go click on it" while a question stands, or after nothing was found: what "it" is stays
    /// unsaid, so it is asked again and not guessed.
    pub(super) fn it_is_unsaid(&self, text: &str) -> Option<String> {
        if !presses_it(text) {
            return None;
        }
        self.standing_question().or_else(|| {
            self.last_outcome()
                .filter(|o| o.contains("could not find") || o.contains("not see"))
                .map(|_| "Click on what? Tell me its name, or where it is.".to_string())
        })
    }

    /// The press an answer to the last "which one?" stands for, or `None` when it is no answer.
    pub(super) async fn answers_which(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        let (at, _, choices) = self
            .asked_which
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        if at.elapsed() > TTL {
            return None;
        }
        let els = self.fresh_screen(cancel, rep).await;
        // The numbers of things change when the screen is read again; name and order stay.
        let now: Vec<Option<&Element>> = choices
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if let Some(e) = els
                    .iter()
                    .find(|e| e.r#ref == c.r#ref && e.label == c.label)
                {
                    return Some(e);
                }
                let nth = choices[..i].iter().filter(|o| o.label == c.label).count();
                els.iter().filter(|e| e.label == c.label).nth(nth)
            })
            .collect();
        let spots: Vec<Option<(i64, i64)>> = now
            .iter()
            .map(|e| {
                e.and_then(|e| e.frame)
                    .map(|f| (f.0 + f.2 / 2, f.1 + f.3 / 2))
            })
            .collect();
        let Some(i) = meant(text, &choices, &spots) else {
            // "Uh" and "you do" leave the question standing.
            if words(text)
                .iter()
                .all(|w| AROUND.contains(&w.as_str()) || w == "do")
            {
                *self.asked_which.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((at, 0, choices));
            }
            return None;
        };
        let e = now[i]?;
        rep.rules.push("own.answered".into());
        Some(vec![ToolCall::new("ui_click", json!({ "ref": e.r#ref }))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(l: &str) -> Choice {
        Choice {
            r#ref: "e1".into(),
            spoken: l.into(),
            label: l.into(),
        }
    }

    #[test]
    fn an_answer_is_a_name_or_a_place() {
        let two = [choice("Models"), choice("Model Fallbacks")];
        let column = [Some((100, 280)), Some((100, 410))];
        for (t, i) in [
            ("models", 0),
            (
                "Uh no, just uh I want you to just click on the models one, not the second one.",
                0,
            ),
            ("model fallbacks please", 1),
            ("the top one", 0),
            ("the one at the bottom", 1),
        ] {
            assert_eq!(meant(t, &two, &column), Some(i), "{t}");
        }
        assert_eq!(meant("the left one", &two, &column), None);
        for t in ["open Safari", "what is a fallback", "you do", "scroll down"] {
            assert_eq!(meant(t, &two, &column), None, "{t}");
        }
        let same = [choice("Models"), choice("Models")];
        let row = [Some((900, 280)), Some((100, 280))];
        assert_eq!(meant("the left one", &same, &row), Some(1));
        assert_eq!(
            meant("the one on the right side please", &same, &row),
            Some(0)
        );
        assert_eq!(meant("models on the left", &same, &row), Some(1));
        assert_eq!(meant("models", &same, &row), None);
    }

    #[test]
    fn left_and_right_change_over() {
        assert_eq!(
            mirrored("the bell on the left side").as_deref(),
            Some("the bell on the right side")
        );
        assert_eq!(mirrored("the bell at the top"), None);
        assert_eq!(mirrored("from left to right"), None);
    }
}
